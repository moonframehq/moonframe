//! Real child-process interactive playback tests (pause, seek, resume, cancel
//! while paused, and peer loss while paused).
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use {
    moonframe_desktop::transport::{
        self, ControlledPlayback, Outcome, Peer, PeerControl, Playback, TransportStatus,
    },
    std::{
        env, io,
        process::{self, Command, Stdio},
        sync::{Arc, atomic::AtomicBool, mpsc},
        thread,
        time::Duration,
    },
};

const MODE: &str = "MOONFRAME_TEST_CONTROLLED_MODE";
const TOTAL: u64 = 144_000;
const RATE: u32 = 48_000;

fn wav_fixture() -> Vec<u8> {
    b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xbb\0\0\x80\xbb\0\0\x01\0\x08\0data\x02\0\0\0\x80\x80".to_vec()
}

struct SyntheticPlayer {
    mode: String,
    playing: bool,
    position: u64,
    complete_on_resume: bool,
}

impl Playback for SyntheticPlayer {
    fn finished(&mut self) -> Result<bool, String> {
        Ok(
            (self.complete_on_resume && self.playing && self.position >= TOTAL)
                || (self.mode == "complete_at_end" && !self.playing && self.position >= TOTAL),
        )
    }
}

impl ControlledPlayback for SyntheticPlayer {
    fn status(&self) -> TransportStatus {
        TransportStatus {
            playing: self.playing,
            position: self.position,
            total: TOTAL,
            sample_rate: RATE,
        }
    }

    fn pause(&mut self) -> Result<TransportStatus, String> {
        self.playing = false;
        if self.mode == "exit_after_pause" {
            // Delay slightly so parent receives paused status and enters blocking read.
            thread::sleep(Duration::from_millis(20));
            process::exit(9);
        }
        Ok(self.status())
    }

    fn resume(&mut self) -> Result<TransportStatus, String> {
        if self.mode == "complete_at_end" && self.position >= TOTAL {
            // Mirrors PreviewPlayer::resume at EOF: stays stopped with finished() == true.
            self.playing = false;
            return Ok(self.status());
        }
        self.playing = true;
        if self.mode == "complete_on_resume" {
            self.position = TOTAL;
            self.complete_on_resume = true;
        }
        Ok(self.status())
    }

    fn seek(&mut self, frame: u64) -> Result<TransportStatus, String> {
        if self.mode == "reject_seek" && frame > TOTAL {
            return Err("invalid".into());
        }
        self.position = frame.min(TOTAL);
        if self.mode == "complete_at_end" && self.position >= TOTAL {
            // Mirrors PreviewPlayer::seek at EOF: drops stream (`playing = false`)
            // while `finished()` is now true.
            self.playing = false;
        }
        Ok(self.status())
    }
}

#[test]
fn controlled_child_peer() -> io::Result<()> {
    let Ok(mode) = env::var(MODE) else {
        return Ok(());
    };
    transport::serve_controlled(|bytes| {
        if bytes != wav_fixture() {
            return Err("invalid".into());
        }
        Ok(SyntheticPlayer {
            mode,
            playing: true,
            position: 12_000,
            complete_on_resume: false,
        })
    })
}

fn launch(mode: &str) -> io::Result<Peer> {
    Peer::spawn(
        Command::new(env::current_exe()?)
            .args([
                "--exact",
                "controlled_child_peer",
                "--nocapture",
                "--test-threads=1",
            ])
            .stdout(Stdio::null())
            .env(MODE, mode),
    )
}

#[test]
fn pause_seek_while_paused_and_resume_to_completion() -> io::Result<()> {
    let peer = launch("complete_on_resume")?;
    let (ctrl_tx, ctrl_rx) = mpsc::channel::<PeerControl>();
    let (status_tx, status_rx) = mpsc::channel::<TransportStatus>();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = cancel.clone();

    let worker = thread::spawn(move || {
        peer.play_controlled(
            "ctrl.1",
            &wav_fixture(),
            &cancel_worker,
            move |ctrl| {
                let _ = ctrl_tx.send(ctrl);
            },
            move |status| {
                let _ = status_tx.send(status);
            },
        )
    });

    let ctrl = ctrl_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let initial = status_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(initial, TransportStatus {
        playing: true,
        position: 12_000,
        total: TOTAL,
        sample_rate: RATE,
    });

    // Pause, then verify no spurious status polls arrive while paused.
    ctrl.pause()?;
    let paused = status_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!paused.playing);
    assert_eq!(paused.position, 12_000);
    assert!(status_rx.recv_timeout(Duration::from_millis(120)).is_err());

    // Seek while paused: remains paused at exact requested frame.
    ctrl.seek(72_000)?;
    let sought = status_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!sought.playing);
    assert_eq!(sought.position, 72_000);

    // Resume and complete cleanly.
    ctrl.resume()?;
    let resumed = status_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(resumed.playing);
    assert_eq!(resumed.position, TOTAL);

    assert_eq!(worker.join().unwrap()?, Outcome::Completed);
    Ok(())
}

#[test]
fn cancel_while_paused_wakes_immediately_without_polling() -> io::Result<()> {
    let peer = launch("wait")?;
    let (ctrl_tx, ctrl_rx) = mpsc::channel::<PeerControl>();
    let (status_tx, status_rx) = mpsc::channel::<TransportStatus>();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = cancel.clone();

    let worker = thread::spawn(move || {
        peer.play_controlled(
            "ctrl.2",
            &wav_fixture(),
            &cancel_worker,
            move |ctrl| {
                let _ = ctrl_tx.send(ctrl);
            },
            move |status| {
                let _ = status_tx.send(status);
            },
        )
    });

    let ctrl = ctrl_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let _initial = status_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    ctrl.pause()?;
    let paused = status_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!paused.playing);

    // Cancel while paused wakes the blocked child immediately.
    ctrl.cancel();
    assert_eq!(worker.join().unwrap()?, Outcome::Cancelled);
    Ok(())
}

#[test]
fn child_loss_while_paused_reports_unknown_immediately() -> io::Result<()> {
    let peer = launch("exit_after_pause")?;
    let (ctrl_tx, ctrl_rx) = mpsc::channel::<PeerControl>();
    let (status_tx, status_rx) = mpsc::channel::<TransportStatus>();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = cancel.clone();

    let worker = thread::spawn(move || {
        peer.play_controlled(
            "ctrl.3",
            &wav_fixture(),
            &cancel_worker,
            move |ctrl| {
                let _ = ctrl_tx.send(ctrl);
            },
            move |status| {
                let _ = status_tx.send(status);
            },
        )
    });

    let ctrl = ctrl_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let _initial = status_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    ctrl.pause()?;
    assert_eq!(worker.join().unwrap()?, Outcome::Unknown);
    Ok(())
}

#[test]
fn seek_to_end_while_playing_completes_without_hanging() -> io::Result<()> {
    let peer = launch("complete_at_end")?;
    let (ctrl_tx, ctrl_rx) = mpsc::channel::<PeerControl>();
    let (status_tx, status_rx) = mpsc::channel::<TransportStatus>();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = cancel.clone();

    let worker = thread::spawn(move || {
        peer.play_controlled(
            "ctrl.4",
            &wav_fixture(),
            &cancel_worker,
            move |ctrl| {
                let _ = ctrl_tx.send(ctrl);
            },
            move |status| {
                let _ = status_tx.send(status);
            },
        )
    });

    let ctrl = ctrl_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let initial = status_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(initial.playing);

    // Seeking to the duration while playing leaves no active stream (`playing == false`)
    // and `finished() == true`; child must finish immediately instead of parking.
    ctrl.seek(TOTAL)?;
    let at_end = status_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!at_end.playing);
    assert_eq!(at_end.position, TOTAL);

    assert_eq!(worker.join().unwrap()?, Outcome::Completed);
    Ok(())
}

#[test]
fn seek_past_end_while_paused_clamps_and_completes_without_hanging() -> io::Result<()> {
    let peer = launch("complete_at_end")?;
    let (ctrl_tx, ctrl_rx) = mpsc::channel::<PeerControl>();
    let (status_tx, status_rx) = mpsc::channel::<TransportStatus>();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = cancel.clone();

    let worker = thread::spawn(move || {
        peer.play_controlled(
            "ctrl.5",
            &wav_fixture(),
            &cancel_worker,
            move |ctrl| {
                let _ = ctrl_tx.send(ctrl);
            },
            move |status| {
                let _ = status_tx.send(status);
            },
        )
    });

    let ctrl = ctrl_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let _initial = status_rx.recv_timeout(Duration::from_secs(5)).unwrap();

    // Idempotent double-pause stays paused.
    ctrl.pause()?;
    assert!(
        !status_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .playing
    );
    ctrl.pause()?;
    assert!(
        !status_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .playing
    );

    // Seeking past total clamps cleanly and completes immediately without starting playback.
    ctrl.seek(u64::MAX)?;
    let clamped = status_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!clamped.playing);
    assert_eq!(clamped.position, TOTAL);

    assert_eq!(worker.join().unwrap()?, Outcome::Completed);
    Ok(())
}

#[test]
fn seek_acks_follow_successful_commands_in_socket_order() -> io::Result<()> {
    let mut responses = Vec::new();
    let outcome = launch("reject_seek")?.play_controlled_with_seek_acks(
        "ctrl.ordered",
        &wav_fixture(),
        &AtomicBool::new(false),
        |ctrl| {
            // Queue everything before reading even the initial status.
            ctrl.seek(72_000).unwrap();
            ctrl.pause().unwrap();
            ctrl.seek(72_000).unwrap();
            ctrl.resume().unwrap();
            ctrl.seek(75_000).unwrap();
            ctrl.seek(TOTAL + 1).unwrap();
        },
        |s, ack| responses.push((s.position, s.playing, ack)),
    )?;
    assert_eq!(outcome, Outcome::Failed("invalid".into()));
    assert_eq!(responses, [
        (12_000, true, false),
        (72_000, true, true),
        (72_000, false, false),
        (72_000, false, true),
        (72_000, true, false),
        (75_000, true, true),
    ]);
    Ok(())
}
