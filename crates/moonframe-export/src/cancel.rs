//! Stops an export at the user's word, whatever tool it is waiting for.

use {
    crate::Error,
    std::{
        io::Read,
        process::{Child, Command, ExitStatus, Stdio},
        sync::{
            Arc, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    },
};

/// Shared by who asks and who works: clones cancel together.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<State>);

#[derive(Debug, Default)]
struct State {
    cancelled: AtomicBool,
    running: Mutex<Vec<Arc<Running>>>,
}

/// A program started here. The lock is only ever held for a moment, so that
/// stopping it never waits for it.
#[derive(Debug)]
pub(crate) struct Running(Mutex<Child>);

/// What a program said.
pub(crate) struct Output {
    pub(crate) ok: bool,
    pub(crate) out: Vec<u8>,
    pub(crate) err: Vec<u8>,
}

/// How long a tool may run.
const LIMIT: Duration = Duration::from_secs(600);
/// How long a tool may take to put away what it was doing.
const GRACE: Duration = Duration::from_secs(5);
/// More than any tool here says.
const MAX_SAID: u64 = 4 << 20;

impl Cancel {
    /// Does not wait: the export ends soon after with [`Error::Cancelled`].
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::SeqCst);
        let running = lock(&self.0.running).clone();
        for one in &running {
            one.end();
        }
        if running.is_empty() {
            return;
        }
        // One that takes no notice is stopped; for one that did, this is
        // nothing.
        thread::spawn(move || {
            thread::sleep(GRACE);
            running.iter().for_each(|one| one.kill());
        });
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::SeqCst)
    }

    pub(crate) fn check(&self) -> Result<(), Error> {
        if self.is_cancelled() {
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    /// Runs `command` to its end, for no longer than `limit`.
    pub(crate) fn run(&self, command: &mut Command, limit: Duration) -> Result<Output, Error> {
        self.start(command, limit, true)
    }

    /// `stops` is whether cancelling ends the program, and not only what
    /// comes after it.
    fn start(&self, command: &mut Command, limit: Duration, stops: bool) -> Result<Output, Error> {
        self.check()?;
        let tool = command.get_program().to_string_lossy().into_owned();
        let failed = |said: String| Error::Tool {
            tool: tool.clone(),
            said,
        };
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| failed(error.to_string()))?;
        let (out, err) = (listen(child.stdout.take()), listen(child.stderr.take()));
        let running = Arc::new(Running(Mutex::new(child)));
        if stops {
            lock(&self.0.running).push(running.clone());
            // Cancelled as it started, before it was there to be stopped.
            if self.is_cancelled() {
                running.end();
            }
        }
        let until = Instant::now() + limit;
        let left = || until.saturating_duration_since(Instant::now());
        // Both end as the program does.
        let said = (|| {
            Some((
                out.recv_timeout(left()).ok()?,
                err.recv_timeout(left()).ok()?,
            ))
        })();
        if said.is_none() {
            running.kill();
        }
        let status = running.reap();
        lock(&self.0.running).retain(|one| !Arc::ptr_eq(one, &running));
        self.check()?;
        let (out, err) = said.ok_or_else(|| failed("it took too long".to_owned()))?;
        let ok = status.is_some_and(|status| status.success());
        Ok(Output { ok, out, err })
    }

    /// [`Self::run`] for a tool whose word is only whether it worked.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn tool(&self, command: &mut Command) -> Result<(), Error> {
        worked(command, |command| self.start(command, LIMIT, true))
    }

    /// [`Self::tool`] for one that would leave something behind if it were
    /// stopped: cancelling waits for its end.
    pub(crate) fn whole_tool(&self, command: &mut Command) -> Result<(), Error> {
        worked(command, |command| self.start(command, LIMIT, false))
    }
}

fn worked(
    command: &mut Command,
    run: impl FnOnce(&mut Command) -> Result<Output, Error>,
) -> Result<(), Error> {
    let output = run(command)?;
    if output.ok {
        return Ok(());
    }
    Err(Error::Tool {
        tool: command.get_program().to_string_lossy().into_owned(),
        said: last(&output.err),
    })
}

impl Running {
    pub(crate) fn new(child: Child) -> Self {
        Self(Mutex::new(child))
    }

    pub(crate) fn is_running(&self) -> bool {
        matches!(lock(&self.0).try_wait(), Ok(None))
    }

    /// Asks it to end.
    fn end(&self) {
        #[cfg(unix)]
        {
            let mut child = lock(&self.0);
            // Only one not reaped yet still owns its number.
            if matches!(child.try_wait(), Ok(None)) {
                let _ = rustix::process::kill_process(
                    rustix::process::Pid::from_child(&child),
                    rustix::process::Signal::TERM,
                );
            }
        }
        #[cfg(not(unix))]
        self.kill();
    }

    pub(crate) fn kill(&self) {
        let _ = lock(&self.0).kill();
    }

    /// Waits for it, once it is known to be ending.
    pub(crate) fn reap(&self) -> Option<ExitStatus> {
        loop {
            match lock(&self.0).try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) => {},
                Err(_) => return None,
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// All that `from` says, once it ends.
fn listen(from: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (said, hear) = mpsc::channel();
    thread::spawn(move || {
        let mut all = Vec::new();
        if let Some(from) = from {
            let _ = from.take(MAX_SAID).read_to_end(&mut all);
        }
        let _ = said.send(all);
    });
    hear
}

/// The end of what a program said, where the reason is.
pub(crate) fn last(said: &[u8]) -> String {
    let said = String::from_utf8_lossy(said);
    let lines: Vec<&str> = said.trim().lines().rev().take(5).collect();
    let lines: Vec<&str> = lines.into_iter().rev().collect();
    lines.join("\n")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
