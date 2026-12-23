//! Asking the program something it answers on its output, without ever
//! waiting for it longer than allowed.

use {
    super::{kill_and_reap, spawn_retrying_busy},
    std::{
        io::{self, Read},
        process::{Child, Command, ExitStatus, Stdio},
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
    let answer = wait(&mut child, &rx, &check);
    if answer.is_err() {
        kill_and_reap(&mut child);
    }
    let (status, output) = answer?;
    if !status.success() {
        return Err(io::Error::other(format!("it ended with {status}")));
    }
    Ok(output)
}

/// Its output, then how it ended. In that order: until it is reaped its
/// process group is surely its own, so what it left running with its output
/// open can still be killed with it.
fn wait(
    child: &mut Child,
    output: &mpsc::Receiver<Vec<u8>>,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<(ExitStatus, Vec<u8>)> {
    let output = loop {
        match output.recv_timeout(POLL) {
            Ok(output) => break output,
            Err(mpsc::RecvTimeoutError::Timeout) => check()?,
            Err(error) => return Err(io::Error::other(error)),
        }
    };
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok((status, output));
        }
        check()?;
        thread::sleep(POLL);
    }
}
