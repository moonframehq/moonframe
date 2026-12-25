//! The connection a chat's calls come over: one more channel of the login that
//! is there already, opened from here, and only while the chat has the tools.

use {
    super::{
        super::{attach, mux, shell::MARK},
        scripts,
    },
    crate::{Shared, lock},
    moonframe_providers::Handle,
    sheprd_client::SshLane,
    std::{
        fmt,
        io::{self, BufRead, BufReader, Read, Write},
        process::{Child, Stdio},
        sync::{Arc, Mutex, PoisonError, mpsc},
        thread,
        time::{Duration, Instant},
    },
};

/// The most one line from there holds: a call of 64 KiB, and its name.
const MAX_LINE: u64 = 66 << 10;

/// How long its `ssh` may take to end by itself.
const EXIT: Duration = Duration::from_secs(2);

/// The connection. Dropped, it ends once what was sent is written.
pub(super) struct Line(mpsc::Sender<String>);

impl fmt::Debug for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Line")
    }
}

impl Line {
    #[cfg(all(test, unix))]
    pub(super) fn to_nobody() -> Self {
        Self(mpsc::channel().0)
    }

    /// Sends `line`, which waits for nothing; false when the connection ended.
    pub(super) fn send(&self, line: String) -> bool {
        self.0.send(line).is_ok()
    }
}

/// Opens the connection `attempt` of chat `id` and reads it until it ends, on
/// a thread.
pub(super) fn open(shared: &Shared, host: &Handle, id: &str, attempt: u64) {
    let (worker, wakes, chat) = (Arc::clone(shared), host.clone(), id.to_owned());
    let spawned = thread::Builder::new()
        .name("chat-tools".to_owned())
        .spawn(move || {
            if let Err(error) = hold(&worker, &wakes, (&chat, attempt)) {
                tracing::debug!("chat: a line for tools: {error}");
            }
            super::ended(&mut lock(&worker), &chat, attempt);
            wakes.wake();
        });
    if spawned.is_err() {
        super::ended(&mut lock(shared), id, attempt);
    }
}

fn hold(shared: &Shared, host: &Handle, (id, attempt): (&str, u64)) -> io::Result<()> {
    let Some(goal) = attach::goal(&lock(shared), id) else {
        return Ok(());
    };
    let reached = goal.hosts.machine(&goal.host).and_then(|machine| {
        let script = scripts::line(&goal.place, MARK);
        machine.command(&script, SshLane::Stream)
    });
    // The channel is free again once the script has ended.
    let (mut command, _channel) = reached.map_err(|fault| io::Error::other(fault.to_string()))?;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let pipes = child.stdout.take().zip(child.stdin.take());
    let child = Arc::new(Mutex::new(child));
    let result = match pipes {
        Some((stdout, stdin)) => talk(shared, host, (id, attempt), &child, stdout, stdin),
        None => Err(io::ErrorKind::BrokenPipe.into()),
    };
    let mut child = child.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = child.kill();
    let _ = child.wait();
    result
}

fn talk(
    shared: &Shared,
    host: &Handle,
    (id, attempt): (&str, u64),
    child: &Arc<Mutex<Child>>,
    mut stdout: impl Read,
    mut stdin: impl Write + Send + 'static,
) -> io::Result<()> {
    if !mux::skip_noise(&mut stdout) {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let (sends, lines) = mpsc::channel::<String>();
    let ends = Arc::clone(child);
    thread::Builder::new()
        .name("chat-tools-out".to_owned())
        .spawn(move || {
            for line in lines {
                if writeln!(stdin, "{line}")
                    .and_then(|()| stdin.flush())
                    .is_err()
                {
                    break;
                }
            }
            // The script there ends as its input does; killed before that, it
            // would leave its reader behind.
            drop(stdin);
            end(&ends);
        })?;
    let line = Line(sends);
    // Turned off, or closed, while it was made.
    if !super::opened(&mut lock(shared), id, attempt, line) {
        return Ok(());
    }
    host.wake();
    let mut stdout = BufReader::new(stdout);
    loop {
        let mut said = Vec::new();
        let read = (&mut stdout).take(MAX_LINE).read_until(b'\n', &mut said)?;
        if read == 0 {
            return Ok(());
        }
        // Cut short, or longer than any call: nothing after it can be told.
        if said.pop() != Some(b'\n') {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let Ok(said) = String::from_utf8(said) else {
            continue;
        };
        super::heard(shared, id, &said);
        host.wake();
    }
}

/// Waits for `child` to end by itself, then ends it.
fn end(child: &Mutex<Child>) {
    let deadline = Instant::now() + EXIT;
    let child = || child.lock().unwrap_or_else(PoisonError::into_inner);
    while Instant::now() < deadline {
        if !matches!(child().try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _ = child().kill();
}
