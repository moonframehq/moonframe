//! SIGKILL either real process at each stage of one preview. The test binary
//! plays all roles, with inherited output proving when a process is gone.
#![cfg(unix)]
use {
    moonframe_desktop::transport::{self, Outcome, Peer, Playback},
    std::{
        cell::Cell,
        env, fs,
        io::{self, Read, Write},
        os::{fd::OwnedFd, unix::net::UnixStream},
        process::{Command, Stdio},
        sync::atomic::AtomicBool,
        thread,
        time::Duration,
    },
};

const HELPER: &str = "MOONFRAME_TEST_LOSS_HELPER";
const HOST: &str = "MOONFRAME_TEST_LOSS_HOST";
const READY: &str = "host-is-ready";
const PLAYING: &str = "playback-started";
const RELEASED: &str = "playback-released";
// Below the protocol's own 15 second timeout, so a helper that merely gives
// up eventually does not pass for one that noticed its host was gone.
const PROMPT: Duration = Duration::from_secs(10);

struct Probe {
    finished: bool,
}

impl Playback for Probe {
    fn finished(&mut self) -> Result<bool, String> {
        Ok(self.finished)
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        say(RELEASED);
    }
}

fn say(marker: &str) {
    let mut out = io::stderr().lock();
    let _ = writeln!(out, "\n{marker}");
}

fn role(name: &str, key: &str, value: &str) -> io::Result<Command> {
    let mut command = Command::new(env::current_exe()?);
    command
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .env_remove(HOST)
        .env(key, value)
        .stdout(Stdio::null());
    Ok(command)
}

fn helper(mode: &str) -> io::Result<Command> {
    role("helper_process", HELPER, mode)
}

/// Returns a stream that ends once every process holding it has exited.
fn watch(command: &mut Command) -> io::Result<UnixStream> {
    let (local, remote) = UnixStream::pair()?;
    command.stderr(OwnedFd::from(remote));
    local.set_read_timeout(Some(PROMPT))?;
    Ok(local)
}

fn sigkill(pid: u32) -> io::Result<()> {
    let status = Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .status()?;
    assert!(status.success());
    Ok(())
}

fn exists(pid: u32) -> io::Result<bool> {
    Ok(Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()?
        .success())
}

#[test]
fn helper_process() -> io::Result<()> {
    let Ok(mode) = env::var(HELPER) else {
        return Ok(());
    };
    transport::serve(|_| {
        say(PLAYING);
        Ok(Probe {
            finished: mode == "finish",
        })
    })
}

/// Stop at one stage and wait for the test to kill this process.
#[test]
fn host_process() -> io::Result<()> {
    let Ok(stage) = env::var(HOST) else {
        return Ok(());
    };
    if stage == "handles" {
        return handles_stay_level();
    }
    let hang = || loop {
        say(READY);
        thread::sleep(PROMPT * 6);
    };
    let peer = Peer::spawn(&mut helper("wait")?)?;
    if stage == "before" {
        hang();
    }
    let mut polls = 0;
    peer.play_while(
        "op",
        &[1; 200_000],
        || {
            polls += 1;
            // The first poll precedes Begin, the third follows one chunk.
            if stage == "admitted" && polls == 3 {
                hang();
            }
            false
        },
        hang,
    )?;
    Ok(())
}

fn handles_stay_level() -> io::Result<()> {
    let count = || fs::read_dir("/dev/fd").map(Iterator::count);
    let run =
        || Peer::spawn(&mut helper("finish")?)?.play("op", &[1], &AtomicBool::new(false), || {});
    run()?;
    let before = count()?;
    for _ in 0..3 {
        assert_eq!(run()?, Outcome::Completed);
        let peer = Peer::spawn(&mut helper("wait")?)?;
        let pid = peer.id();
        let result = peer.play("op", &[1], &AtomicBool::new(false), || {
            assert!(sigkill(pid).is_ok());
        })?;
        assert_eq!(result, Outcome::Unknown);
    }
    assert_eq!(count()?, before);
    Ok(())
}

#[test]
fn killing_the_host_stops_its_helper_at_every_stage() -> io::Result<()> {
    for (stage, plays) in [("before", false), ("admitted", false), ("playing", true)] {
        let mut command = role("host_process", HOST, stage)?;
        let mut output = watch(&mut command)?;
        let mut host = command.spawn()?;
        drop(command);
        let mut seen = Vec::new();
        let mut buffer = [0; 4096];
        while !String::from_utf8_lossy(&seen).contains(READY) {
            let n = output.read(&mut buffer)?;
            assert_ne!(n, 0, "{stage}: host exited early");
            seen.extend_from_slice(&buffer[..n]);
        }
        host.kill()?;
        host.wait()?;
        // The helper inherited this stream too. It only ends with the helper.
        output.read_to_end(&mut seen)?;
        let seen = String::from_utf8_lossy(&seen);
        assert_eq!(seen.matches(PLAYING).count(), usize::from(plays), "{stage}");
        assert_eq!(
            seen.matches(RELEASED).count(),
            usize::from(plays),
            "{stage}"
        );
    }
    Ok(())
}

#[test]
fn killing_the_helper_is_reported_once_and_reaped() -> io::Result<()> {
    for stage in ["before", "admitted", "playing"] {
        let mut command = helper("wait")?;
        let mut output = watch(&mut command)?;
        let peer = Peer::spawn(&mut command)?;
        drop(command);
        let pid = peer.id();
        let mut seen = String::new();
        if stage == "before" {
            sigkill(pid)?;
            // The signal is only on its way. A helper still running could
            // accept the operation, so wait until it has really gone.
            output.read_to_string(&mut seen)?;
        }
        let mut polls = 0;
        let mut started = 0;
        let result = peer.play_while(
            "op",
            &[1; 200_000],
            || {
                polls += 1;
                if stage == "admitted" && polls == 3 {
                    assert!(sigkill(pid).is_ok());
                }
                false
            },
            || {
                started += 1;
                assert!(sigkill(pid).is_ok());
            },
        );
        if stage == "before" {
            assert!(result.is_err());
        } else {
            assert_eq!(result?, Outcome::Unknown, "{stage}");
        }
        assert_eq!(started, usize::from(stage == "playing"));
        assert!(!exists(pid)?, "{stage}: helper was not reaped");
        output.read_to_string(&mut seen)?;
        assert_eq!(seen.matches(PLAYING).count(), started, "{stage}: replayed");
    }
    Ok(())
}

#[test]
fn finishing_before_a_late_cancel_stays_completed() -> io::Result<()> {
    let mut command = helper("finish")?;
    let mut output = watch(&mut command)?;
    let peer = Peer::spawn(&mut command)?;
    drop(command);
    let gone = Cell::new(false);
    let result = peer.play_while(
        "op",
        &[1],
        || gone.get(),
        || {
            // Cancel only after the helper has reported its result and exited.
            assert!(output.read_to_end(&mut Vec::new()).is_ok());
            gone.set(true);
        },
    )?;
    assert_eq!(result, Outcome::Completed);
    Ok(())
}

#[test]
fn repeated_and_killed_previews_do_not_leak_handles() -> io::Result<()> {
    // A process of its own, where no other test opens or closes files.
    assert!(
        role("host_process", HOST, "handles")?
            .stderr(Stdio::null())
            .status()?
            .success()
    );
    Ok(())
}
