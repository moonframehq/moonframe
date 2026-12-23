//! Asking the program something it answers on its output, without ever
//! waiting for it longer than allowed.

use {
    super::{kill_and_reap, spawn_retrying_busy},
    std::{
        io::{self, Read},
        process::{Command, Stdio},
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    },
};

/// How often a running program is looked at.
const POLL: Duration = Duration::from_millis(10);

pub(crate) struct Bounds<'a> {
    pub deadline: Instant,
    /// How much of its output to keep in memory; the rest is drained.
    pub keep: u64,
    /// Whether nobody waits for the answer any more.
    pub cancelled: &'a dyn Fn() -> bool,
}

/// What `command` wrote to its output, once it succeeded. One that is late or
/// no longer wanted is killed, with all it started.
pub(super) fn output(command: &mut Command, bounds: &Bounds<'_>) -> io::Result<Vec<u8>> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let check = || {
        if (bounds.cancelled)() {
            Err(io::Error::other("nobody waits for it any more"))
        } else if Instant::now() >= bounds.deadline {
            Err(io::ErrorKind::TimedOut.into())
        } else {
            Ok(())
        }
    };
    check()?;
    let mut child = spawn_retrying_busy(command, bounds.deadline)?;
    let Some(mut stdout) = child.stdout.take() else {
        kill_and_reap(&mut child);
        return Err(io::Error::other("it has no output"));
    };
    let keep = bounds.keep;
    let (tx, rx) = mpsc::channel();
    let reader = thread::Builder::new()
        .name("chat-output".to_owned())
        .spawn(move || {
            let mut output = Vec::new();
            let _ = (&mut stdout).take(keep).read_to_end(&mut output);
            let _ = io::copy(&mut stdout, &mut io::sink());
            let _ = tx.send(output);
        });
    if let Err(error) = reader {
        kill_and_reap(&mut child);
        return Err(error);
    }
    let status = loop {
        let waited = match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => check(),
            Err(error) => Err(error),
        };
        if let Err(error) = waited {
            kill_and_reap(&mut child);
            return Err(error);
        }
        thread::sleep(POLL);
    };
    if !status.success() {
        return Err(io::Error::other(format!("it ended with {status}")));
    }
    // Something it left running may still hold its output open.
    loop {
        match rx.recv_timeout(POLL) {
            Ok(output) => return Ok(output),
            Err(mpsc::RecvTimeoutError::Timeout) => check()?,
            Err(error) => return Err(io::Error::other(error)),
        }
    }
}
