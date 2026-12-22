//! Run the test executable itself in the role of a separately launched player.
#![cfg(unix)]
use {
    moonframe_desktop::transport::{self, Outcome, Peer, Playback},
    std::{
        env, io,
        process::{self, Command, Stdio},
        sync::atomic::{AtomicBool, Ordering},
    },
};

const MODE: &str = "MOONFRAME_TEST_PLAYER_MODE";

fn payload() -> Vec<u8> {
    // More than two windows, including a non-aligned final frame.
    (0..600_003).map(|n| (n % 251) as u8).collect()
}

struct Probe(String);

impl Playback for Probe {
    fn finished(&mut self) -> Result<bool, String> {
        match self.0.as_str() {
            "lose_device" => Err("private device identity".into()),
            "exit_running" => process::exit(7),
            "wait" => Ok(false),
            _ => Ok(true),
        }
    }
}

#[test]
fn child_peer() -> io::Result<()> {
    let Ok(mode) = env::var(MODE) else {
        return Ok(());
    };
    if mode == "exit_before_hello" {
        process::exit(7);
    }
    transport::serve(|bytes| {
        if mode == "exit_admitted" {
            process::exit(7);
        }
        if bytes != payload() {
            return Err("invalid".into());
        }
        if mode == "reject" {
            return Err("busy".into());
        }
        Ok(Probe(mode))
    })
}

fn launch(mode: &str) -> io::Result<Peer> {
    Peer::spawn(
        Command::new(env::current_exe()?)
            .args(["--exact", "child_peer", "--nocapture", "--test-threads=1"])
            .stdout(Stdio::null())
            .env(MODE, mode),
    )
}

#[test]
fn full_ordered_transfer_with_one_running_notification() -> io::Result<()> {
    let mut ran = false;
    let result =
        launch("complete")?.play("op:one", &payload(), &AtomicBool::new(false), || ran = true)?;
    assert_eq!(result, Outcome::Completed);
    assert!(ran);
    Ok(())
}

#[test]
fn failed_start_never_runs_and_lost_device_is_redacted() -> io::Result<()> {
    let cancel = AtomicBool::new(false);
    let result =
        launch("reject")?.play("op1", &payload(), &cancel, || panic!("unexpected start"))?;
    assert_eq!(result, Outcome::Failed("busy".into()));
    let mut ran = false;
    let result = launch("lose_device")?.play("op2", &payload(), &cancel, || ran = true)?;
    assert_eq!(result, Outcome::Failed("device_failed".into()));
    assert!(ran);
    Ok(())
}

#[test]
fn early_loss_is_an_error_admitted_loss_is_unknown() -> io::Result<()> {
    assert!(launch("exit_before_hello").is_err());
    for (mode, expected) in [("exit_admitted", false), ("exit_running", true)] {
        let mut ran = false;
        let result =
            launch(mode)?.play("op3", &payload(), &AtomicBool::new(false), || ran = true)?;
        assert_eq!(result, Outcome::Unknown);
        assert_eq!(ran, expected);
    }
    Ok(())
}

#[test]
fn stop_during_playback_waits_for_confirmation() -> io::Result<()> {
    let cancel = AtomicBool::new(false);
    let result = launch("wait")?.play("op4", &payload(), &cancel, || {
        cancel.store(true, Ordering::Release)
    })?;
    assert_eq!(result, Outcome::Cancelled);
    Ok(())
}

#[test]
fn cancellation_before_transfer_between_chunks_and_before_start() -> io::Result<()> {
    for stop in [1, 3, 5, 6] {
        let mut polls = 0;
        let result = launch("reject")?.play_while(
            "op5",
            &vec![0; 3 * 65536],
            || {
                polls += 1;
                polls == stop
            },
            || panic!("unexpected start"),
        )?;
        assert_eq!(result, Outcome::Cancelled);
    }
    Ok(())
}

#[test]
fn malformed_request_fails_locally() -> io::Result<()> {
    for (operation, bytes) in [("/path", b"x".as_slice()), ("op6", b"")] {
        assert_eq!(
            launch("reject")?
                .play(operation, bytes, &AtomicBool::new(false), || {})
                .err()
                .ok_or_else(|| io::Error::other("expected rejection"))?
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
    Ok(())
}
