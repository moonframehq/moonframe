//! One agent being installed: its recipe, run with no terminal and no longer
//! than allowed, on a thread of its own.

use {
    super::Setup,
    crate::{
        Chats, State, lock,
        program::{apart, kill_and_reap},
    },
    herdr_chat_protocol::Agent,
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        io::{BufRead, BufReader, ErrorKind, Read},
        process::{Command, Stdio},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    },
};

/// How long an install may take: some download a hundred megabytes and more.
const TIMEOUT: Duration = Duration::from_secs(600);
/// How often a running one is looked at.
const POLL: Duration = Duration::from_millis(50);
/// What a recipe writes before each step it begins.
const STEP: &str = "SHEPRD_STEP:";
/// The most of a line of its output that is kept, in bytes.
const LINE: usize = 1024;
/// Lines read and not looked at yet: past these its output waits.
const LINES: usize = 64;

#[derive(Debug, PartialEq, Eq)]
enum Phase {
    Running,
    /// Installed, and to be looked for.
    Installed,
    /// Looked for by that look, or a later one.
    Looked(u64),
    Failed(String),
}

pub(super) struct Install {
    pub(super) agent: Agent,
    /// Known once it is installed.
    pub(super) signed_in: bool,
    serial: u64,
    step: String,
    phase: Phase,
    stopped: Arc<AtomicBool>,
    /// Hung up as its thread ends.
    ended: mpsc::Receiver<()>,
}

impl Install {
    fn begin(agent: Agent, serial: u64, ended: mpsc::Receiver<()>) -> Self {
        Self {
            agent,
            signed_in: false,
            serial,
            step: format!("Installing {}…", agent.display_name()),
            phase: Phase::Running,
            stopped: Arc::default(),
            ended,
        }
    }

    pub(super) fn fail(&mut self, why: String) {
        self.phase = Phase::Failed(why);
    }

    /// Whether it waits to be looked for, by the look `number` from now on.
    pub(super) fn look(&mut self, number: u64) -> bool {
        let looks = self.phase == Phase::Installed;
        if looks {
            self.phase = Phase::Looked(number);
        }
        looks
    }

    /// Whether the look `number` tells if it is there.
    pub(super) fn found_by(&self, number: u64) -> bool {
        matches!(self.phase, Phase::Looked(from) if number >= from)
    }

    /// Ends it; hung up once nothing of it runs.
    pub(super) fn stop(self) -> Option<mpsc::Receiver<()>> {
        self.stopped.store(true, Ordering::Release);
        (self.phase == Phase::Running).then_some(self.ended)
    }

    pub(super) fn shared(&self) -> Value {
        let mut shared = json!({
            "agent": self.agent.name(),
            "name": self.agent.display_name(),
            "step": self.step,
        });
        if let Phase::Failed(why) = &self.phase {
            shared["error"] = json!(why);
        }
        shared
    }
}

impl Setup {
    /// The install `serial`, while nobody stopped it.
    fn installing(&mut self, serial: u64) -> Option<&mut Install> {
        self.install.as_mut().filter(|job| job.serial == serial)
    }
}

impl Chats {
    pub(super) fn install(&self, host: &Handle, agent: Agent) -> Result<(), String> {
        let mut state = lock(&self.state);
        let State { setup, .. } = &mut *state;
        if let Some(job) = &setup.install
            && !matches!(job.phase, Phase::Failed(_))
        {
            let name = job.agent.display_name();
            return Err(format!("{name} is being installed: one at a time"));
        }
        let tools = setup.tools;
        #[cfg(windows)]
        let installer = super::windows::installer(agent, self.path.clone())?;
        #[cfg(unix)]
        let script = (tools.script)(agent).ok_or_else(|| {
            let name = agent.display_name();
            format!("{name} can't be installed from here: use its own command")
        })?;
        let (running, ended) = mpsc::channel::<()>();
        let job = Install::begin(agent, setup.next(), ended);
        let (serial, stopped) = (job.serial, Arc::clone(&job.stopped));
        let shared = Arc::clone(&self.state);
        let host = host.clone();
        // Of the user's own shell, for an app started from the desktop.
        #[cfg(unix)]
        let login = !self.isolated;
        #[cfg(unix)]
        let installer = move || Ok(command(&script, login));
        thread::Builder::new()
            .name("chat-install".to_owned())
            .spawn(move || {
                let _running = running;
                let on_step = |step: &str| {
                    let mut state = lock(&shared);
                    if let Some(job) = state.setup.installing(serial) {
                        job.step = step.to_owned();
                        state.dirty = true;
                    }
                    drop(state);
                    host.wake();
                };
                let result = installer().and_then(|cmd| run(cmd, &stopped, TIMEOUT, on_step));
                let signed_in = result.is_ok() && (tools.signed_in)(agent);
                let mut state = lock(&shared);
                let Some(job) = state.setup.installing(serial) else {
                    return;
                };
                job.signed_in = signed_in;
                job.phase = match result {
                    Ok(()) => Phase::Installed,
                    Err(why) => {
                        tracing::warn!("chat: {} was not installed: {why}", agent.name());
                        Phase::Failed(why)
                    },
                };
                state.dirty = true;
                drop(state);
                host.wake();
            })
            .map_err(|error| error.to_string())?;
        setup.install = Some(job);
        setup.sign_in = None;
        Ok(())
    }
}

#[cfg(unix)]
fn command(script: &str, login: bool) -> Command {
    use {
        sheprd_client::{agent_manage, login_env},
        std::ffi::OsString,
    };
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(script).env("NO_COLOR", "1");
    if login {
        login_env::apply(&mut command);
        let home = moonframe_providers::program::home();
        let path: OsString =
            agent_manage::search_path(login_env::path().as_deref(), home.as_deref());
        command.env("PATH", path);
    }
    command
}

enum Line {
    Out(String),
    Err(String),
}

/// Runs `command` to its end, telling each step it begins; why it failed, in
/// its own last words where it had any. Stopped or late, it is killed with all
/// it started.
pub(super) fn run(
    mut command: Command,
    stopped: &AtomicBool,
    timeout: Duration,
    on_step: impl Fn(&str),
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apart(&mut command);
    let check = || {
        if stopped.load(Ordering::Acquire) {
            Err("it was cancelled".to_owned())
        } else if Instant::now() >= deadline {
            Err("It took too long. Check your internet connection, then try again.".to_owned())
        } else {
            Ok(())
        }
    };
    check()?;
    let mut child = command
        .spawn()
        .map_err(|error| format!("The installer can't start: {error}"))?;
    let (lines, heard) = mpsc::sync_channel(LINES);
    if let Some(out) = child.stdout.take() {
        read(out, lines.clone(), Line::Out);
    }
    if let Some(err) = child.stderr.take() {
        read(err, lines.clone(), Line::Err);
    }
    drop(lines);
    let (mut said, mut complained) = (String::new(), String::new());
    let result = loop {
        match heard.recv_timeout(POLL) {
            Ok(Line::Out(line)) => match line.strip_prefix(STEP) {
                Some(step) => on_step(step.trim()),
                None => said = line,
            },
            Ok(Line::Err(line)) => complained = line,
            Err(mpsc::RecvTimeoutError::Timeout) => {},
            // Both ended; it may still be about to.
            Err(mpsc::RecvTimeoutError::Disconnected) => match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => thread::sleep(POLL),
                Err(error) => break Err(error.to_string()),
            },
        }
        if let Err(why) = check() {
            break Err(why);
        }
    };
    if result.is_err() {
        kill_and_reap(&mut child);
    }
    let status = result?;
    if status.success() {
        return Ok(());
    }
    [complained, said]
        .into_iter()
        .find(|words| !words.is_empty())
        .map_or_else(|| Err(format!("The installer stopped ({status}).")), Err)
}

/// Sends each line of `stream` that says something, until it ends.
fn read(stream: impl Read + Send + 'static, lines: mpsc::SyncSender<Line>, of: fn(String) -> Line) {
    let reader = move || {
        let mut stream = BufReader::new(stream);
        while let Some(line) = next_line(&mut stream) {
            let words = String::from_utf8_lossy(&line).trim().to_owned();
            if !words.is_empty() && lines.send(of(words)).is_err() {
                return;
            }
        }
    };
    if let Err(error) = thread::Builder::new()
        .name("chat-install-output".to_owned())
        .spawn(reader)
    {
        tracing::warn!("chat: the installer's output is not read: {error}");
    }
}

/// The first [`LINE`] bytes of the next line of `stream`, the rest of it read
/// and let go; none at its end.
fn next_line(stream: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let mut read = false;
    loop {
        let piece = match stream.fill_buf() {
            Ok(piece) => piece,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        if piece.is_empty() {
            return read.then_some(line);
        }
        read = true;
        let end = piece.iter().position(|byte| *byte == b'\n');
        let words = &piece[..end.unwrap_or(piece.len())];
        line.extend(words.iter().take(LINE - line.len()));
        let used = end.map_or(piece.len(), |end| end + 1);
        stream.consume(used);
        if end.is_some() {
            return Some(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_without_end_takes_no_more_room_than_another() {
        let long = "x".repeat(100_000);
        let text = format!("one\n\n{long}\ntwo");
        let mut stream = BufReader::with_capacity(64, text.as_bytes());
        let lines: Vec<usize> = std::iter::from_fn(|| next_line(&mut stream))
            .map(|line| line.len())
            .collect();
        assert_eq!(lines, [3, 0, LINE, 3]);
    }
}
