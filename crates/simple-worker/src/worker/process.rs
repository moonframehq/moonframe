use std::{
    io,
    os::{fd::OwnedFd, unix::process::CommandExt},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use {
    moonkit_exec::SystemExecReply,
    rustix::{
        event::{PollFd, PollFlags, Timespec, poll},
        fs::{OFlags, fcntl_getfl, fcntl_setfl},
        io::{Errno, read, retry_on_intr},
        process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid},
    },
    signal_hook::{
        consts::{SIGCHLD, SIGHUP, SIGINT, SIGTERM},
        flag,
        low_level::pipe,
    },
};

use crate::worker::error;

// Even two streams of JSON's worst-case six-byte escapes fit in a 1 MiB line.
const LIMIT: usize = 64 * 1024;
const MARKER: &str = "\n[truncated]";

pub(super) fn execute(mut command: Command, timeout: Duration) -> io::Result<SystemExecReply> {
    let cancelled = Arc::new(AtomicBool::new(false));
    // SIGCHLD wakes poll even if grandchildren keep the pipes open. Install
    // the handler before spawn, including when the launcher ignored SIGCHLD.
    let (wake, writer) = io::pipe()?;
    for signal in [SIGHUP, SIGINT, SIGTERM] {
        flag::register(signal, cancelled.clone())?;
        pipe::register(signal, writer.try_clone()?)?;
    }
    pipe::register(SIGCHLD, writer)?;
    if disconnected(&cancelled)? {
        return Ok(error("cancelled"));
    }
    let deadline = Instant::now() + timeout;
    let mut child = command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    // Keep the leader waitable until after killpg, even on normal exit.
    // Its PID cannot be recycled, and grandchildren may still own both pipes.
    let group = Pid::from_child(&child);
    let result = monitor(&mut child, group, deadline, &cancelled, &wake);
    let killed = kill_process_group(group, Signal::KILL);
    if killed.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    if let Err(e) = killed
        && e != Errno::SRCH
    {
        // Darwin reports EPERM for a group whose only member is the
        // unreaped leader. Confirm the group disappeared after wait.
        #[cfg(target_os = "macos")]
        if e != Errno::PERM || rustix::process::test_kill_process_group(group) != Err(Errno::SRCH) {
            return Err(e.into());
        }
        #[cfg(target_os = "linux")]
        return Err(e.into());
    }

    match result? {
        Outcome::Cancelled => Ok(error("cancelled")),
        Outcome::TimedOut => Ok(SystemExecReply::timed_out(timeout)),
        Outcome::Exited(stdout, stderr) => Ok(SystemExecReply::Completed {
            stdout: stdout.finish()?,
            stderr: stderr.finish()?,
            exit_code: status.code().unwrap_or(-1),
        }),
    }
}

enum Outcome {
    Cancelled,
    TimedOut,
    Exited(Capture, Capture),
}

fn disconnected(cancelled: &AtomicBool) -> io::Result<bool> {
    let input = io::stdin();
    let mut fds = [PollFd::new(&input, PollFlags::IN)];
    // EOF or any further input ends this one-command connection.
    let events = retry_on_intr(|| poll(&mut fds, Some(&Timespec::default())))?;
    Ok(events != 0 || cancelled.load(Ordering::Relaxed))
}

fn monitor(
    child: &mut Child,
    group: Pid,
    deadline: Instant,
    cancelled: &AtomicBool,
    wake: &io::PipeReader,
) -> io::Result<Outcome> {
    let mut stdout = Capture::new(child.stdout.take())?;
    let mut stderr = Capture::new(child.stderr.take())?;
    let input = io::stdin();
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(Outcome::TimedOut);
        }
        if cancelled.load(Ordering::Relaxed) {
            return Ok(Outcome::Cancelled);
        }
        if retry_on_intr(|| waitid(WaitId::Pid(group), options))?.is_some() {
            return Ok(Outcome::Exited(stdout, stderr));
        }
        let timeout = Timespec::try_from(remaining).map_err(io::Error::other)?;
        let mut fds = vec![
            PollFd::new(&input, PollFlags::IN),
            PollFd::new(wake, PollFlags::IN),
        ];
        for stream in [&stdout, &stderr] {
            if !stream.closed {
                fds.push(PollFd::new(&stream.pipe, PollFlags::IN));
            }
        }
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) | Err(Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
            Ok(_) => {},
        }
        if !fds[0].revents().is_empty() {
            return Ok(Outcome::Cancelled);
        }
        if fds[1].revents().contains(PollFlags::IN) {
            retry_on_intr(|| read(wake, &mut [0; 64]))?;
        }
        // One nonblocking read per stream keeps a flood on either pipe
        // from starving the other pipe, cancellation or the deadline.
        stdout.drain()?;
        stderr.drain()?;
    }
}

struct Capture {
    pipe: OwnedFd,
    bytes: Vec<u8>,
    closed: bool,
}

impl Capture {
    fn new(pipe: Option<impl Into<OwnedFd>>) -> io::Result<Self> {
        let pipe = pipe
            .ok_or_else(|| io::Error::other("missing output pipe"))?
            .into();
        fcntl_setfl(&pipe, fcntl_getfl(&pipe)? | OFlags::NONBLOCK)?;
        Ok(Self {
            pipe,
            bytes: Vec::new(),
            closed: false,
        })
    }

    fn drain(&mut self) -> io::Result<bool> {
        if self.closed {
            return Ok(false);
        }
        let mut buf = [0; 16384];
        let n = match retry_on_intr(|| read(&self.pipe, &mut buf)) {
            Ok(n) => n,
            Err(Errno::AGAIN) => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        self.closed = n == 0;
        // One extra byte distinguishes an exact fit from truncated output.
        let keep = n.min(LIMIT + 1 - self.bytes.len());
        self.bytes.extend_from_slice(&buf[..keep]);
        Ok(n != 0)
    }

    fn finish(mut self) -> io::Result<String> {
        // Drain already-buffered bytes without waiting for EOF from a
        // descendant that left the group and inherited a writer.
        while self.bytes.len() <= LIMIT && self.drain()? {}
        let mut text = String::from_utf8_lossy(&self.bytes).into_owned();
        if text.len() > LIMIT {
            text.truncate(text.floor_char_boundary(LIMIT - MARKER.len()));
            text.push_str(MARKER);
        }
        Ok(text)
    }
}
