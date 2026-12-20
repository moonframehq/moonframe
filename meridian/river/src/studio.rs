//! Opt-in nested-session fixture. All process, IPC and desktop calls stay
//! on this worker. No named control endpoint or client-supplied identity.
mod runtime;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    io::{self, Read},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{SyncSender, sync_channel},
    thread::{self, JoinHandle},
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub(crate) struct Worker {
    launch: Option<SyncSender<()>>,
    shutdown: UnixStream,
    thread: JoinHandle<Result<()>>,
}

impl Worker {
    pub(crate) fn new(display: &Path) -> io::Result<Self> {
        let display = display.to_owned();
        Self::waiting(move |stop| {
            let root = display.parent().ok_or("missing display directory")?;
            supervise(stop, |replacement| {
                let mut command = Command::new("/usr/bin/python3");
                command
                    .env_clear()
                    .env("HOME", root)
                    .env("XDG_RUNTIME_DIR", root)
                    .env("WAYLAND_DISPLAY", &display)
                    .env("GDK_BACKEND", "wayland")
                    .env("LANG", "C.UTF-8")
                    .current_dir(root)
                    .args([
                        "-I",
                        "-c",
                        include_str!("../studio.py"),
                        if replacement {
                            "replacement"
                        } else {
                            "initial"
                        },
                    ]);
                command
            })
        })
    }

    fn waiting(run: impl FnOnce(&UnixStream) -> Result<()> + Send + 'static) -> io::Result<Self> {
        let (launch, start) = sync_channel(1);
        let (shutdown, stop) = UnixStream::pair()?;
        let thread = thread::Builder::new()
            .name("studio".into())
            .spawn(move || {
                if start.recv().is_err() {
                    return Ok(());
                }
                run(&stop).inspect_err(|err| eprintln!("Studio supervision failed: {err}"))
            })?;
        Ok(Self {
            launch: Some(launch),
            shutdown,
            thread,
        })
    }

    pub(crate) fn launch_once(&mut self) {
        if let Some(launch) = self.launch.take() {
            let _ = launch.try_send(());
        }
    }

    pub(crate) fn finish(self) -> io::Result<()> {
        drop(self.launch);
        drop(self.shutdown);
        self.thread
            .join()
            .map_err(|_| io::Error::other("Studio worker panicked"))?
            .map_err(io::Error::other)
    }
}

struct Process(Child);

impl Process {
    // EOF can precede process exit or come from a child that never exits.
    // Consume the guard so every error and cancellation kills and reaps it
    // before returning. Only a confirmed exit can trigger replacement.
    fn after_disconnect(mut self, stop: &UnixStream) -> io::Result<Option<ExitStatus>> {
        #[cfg(target_os = "linux")]
        let pidfd = {
            use rustix::process::{Pid, PidfdFlags, pidfd_open};
            pidfd_open(Pid::from_child(&self.0), PidfdFlags::empty())?
        };
        // Other Unix targets only build this module for tests. They wait
        // the full grace period unless shutdown interrupts it.
        let mut fds = [
            PollFd::new(stop, PollFlags::IN),
            #[cfg(target_os = "linux")]
            PollFd::new(&pidfd, PollFlags::IN),
        ];
        let grace = Timespec {
            tv_sec: 1,
            tv_nsec: 0,
        };
        poll(&mut fds, Some(&grace))?;
        if !fds[0].revents().is_empty() {
            return Ok(None);
        }
        match self.0.try_wait()? {
            Some(status) => Ok(Some(status)),
            None => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Studio disconnected without exiting",
            )),
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Includes early return on malformed replies, timeout or WM loss.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn(mut command: Command) -> Result<(Process, UnixStream)> {
    let (mut pipe, child) = UnixStream::pair()?;
    let deadline = Some(Duration::from_secs(8));
    pipe.set_read_timeout(deadline)?;
    pipe.set_write_timeout(deadline)?;
    let process = Process(command.stdin(Stdio::from(OwnedFd::from(child))).spawn()?);
    drop(command);
    let mut ready = [0];
    pipe.read_exact(&mut ready)?;
    if ready != *b"R" {
        return Err("unexpected Studio handshake".into());
    }
    Ok((process, pipe))
}

// Sleep until child disconnect or session teardown, with no polling timer.
fn disconnected(mut pipe: &UnixStream, stop: &UnixStream) -> io::Result<bool> {
    let mut fds = [
        PollFd::new(pipe, PollFlags::IN),
        PollFd::new(stop, PollFlags::IN),
    ];
    rustix::io::retry_on_intr(|| poll(&mut fds, None))?;
    if !fds[1].revents().is_empty() {
        return Ok(false);
    }
    // A readable socket can mean bytes or EOF. Unexpected input must
    // never send us into a wait on a still-running process.
    if pipe.read(&mut [0])? != 0 {
        return Err(io::Error::other("unexpected Studio data"));
    }
    Ok(true)
}

fn supervise(stop: &UnixStream, command: impl Fn(bool) -> Command) -> Result<()> {
    let mut host = runtime::Host::new()?;
    let (first, pipe) = spawn(command(false))?;
    let old = host.attach(pipe.try_clone()?)?;
    let _pending = host.preview(&old)?;
    println!(
        "studio active pid={} preview=ack pending=approved",
        first.0.id()
    );
    let eof = disconnected(&pipe, stop)?;
    host.retire(&old)?;
    if !eof {
        return Ok(());
    }
    let Some(status) = first.after_disconnect(stop)? else {
        return Ok(());
    };
    println!("studio retired status={status} pending=revoked target=stale");
    if status.success() {
        return Ok(());
    }

    // One restart on failure. Leave the selection on the same shelf but
    // never repeat the approval, even for the exact same executable.
    let (next, pipe) = spawn(command(true))?;
    let new = host.attach(pipe.try_clone()?)?;
    host.check_replacement(&old, &new)?;
    println!(
        "studio replacement pid={} old=stale fresh=denied",
        next.0.id()
    );
    let eof = disconnected(&pipe, stop)?;
    host.retire(&new)?;
    if eof
        && let Some(status) = next.after_disconnect(stop)?
        && !status.success()
    {
        return Err("Studio replacement failed".into());
    }
    println!("studio stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_window_no_launch() -> Result<()> {
        Worker::new(Path::new("/unused"))?.finish()?;
        Ok(())
    }

    #[test]
    fn first_map_signals_the_worker_once() -> Result<()> {
        let (tx, rx) = sync_channel(1);
        let mut worker = Worker::waiting(move |_| {
            tx.send(())?;
            Ok(())
        })?;
        worker.launch_once();
        worker.launch_once();
        worker.finish()?;
        rx.try_recv()?;
        assert!(rx.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn crash_rotates_authority_without_replaying_input() -> Result<()> {
        let (_keep, stop) = UnixStream::pair()?;
        let launches = std::cell::Cell::new(0);
        supervise(&stop, |replacement| {
            launches.set(launches.get() + 1);
            let mut command = Command::new("python3");
            command.args([
                "-I",
                "-B",
                "-c",
                if replacement {
                    "import os,select; os.write(0,b'R'); assert not select.select([0],[],[],0.1)[0]"
                } else {
                    concat!(
                        "import sys; sys.path.insert(0, '.'); from studio import receive; ",
                        "receive(False); sys.exit(17)"
                    )
                },
            ]);
            command
        })?;
        assert_eq!(launches.get(), 2);
        Ok(())
    }

    #[test]
    fn shutdown_reaps_a_blocked_child_without_restart() -> Result<()> {
        let (end, stop) = UnixStream::pair()?;
        drop(end);
        supervise(&stop, |replacement| {
            assert!(!replacement);
            let mut command = Command::new("python3");
            command.args([
                "-I",
                "-B",
                "-c",
                concat!(
                    "import signal,sys; sys.path.insert(0, '.'); from studio import receive; ",
                    "channel = receive(False); signal.pause()"
                ),
            ]);
            command
        })
    }

    fn check_hung_disconnect(shutdown: bool) -> Result<()> {
        use rustix::process::{Pid, WaitOptions, waitpid};

        let (end, stop) = UnixStream::pair()?;
        let mut command = Command::new("python3");
        // The alarm also bounds this regression if a blocking wait returns.
        command.args([
            "-I",
            "-c",
            concat!(
                "import os,signal; signal.alarm(8); os.write(0,b'R'); ",
                "os.close(0); signal.pause()"
            ),
        ]);
        let (child, pipe) = spawn(command)?;
        let pid = Pid::from_child(&child.0);
        assert!(disconnected(&pipe, &stop)?);
        if shutdown {
            drop(end);
        }
        let start = std::time::Instant::now();
        let result = child.after_disconnect(&stop);
        if shutdown {
            assert!(result?.is_none());
        } else {
            assert!(matches!(result, Err(ref e) if e.kind() == io::ErrorKind::TimedOut));
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(matches!(
            waitpid(Some(pid), WaitOptions::NOHANG),
            Err(rustix::io::Errno::CHILD)
        ));
        Ok(())
    }

    #[test]
    fn disconnect_without_exit_is_bounded_and_reaped() -> Result<()> {
        check_hung_disconnect(false)
    }

    #[test]
    fn shutdown_reaps_even_after_disconnect() -> Result<()> {
        check_hung_disconnect(true)
    }

    #[test]
    fn disconnect_before_ready_fails_closed() -> Result<()> {
        let (_keep, stop) = UnixStream::pair()?;
        assert!(supervise(&stop, |_| Command::new("false")).is_err());
        Ok(())
    }
}
