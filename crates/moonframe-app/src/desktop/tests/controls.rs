//! Real child-process two-view playback test: Cabinet browser + detached
//! `transport` mod window talking over a private Unix socket pair to a real
//! `PreviewPlayer` on a fake audio sink. Verifies exact PCM slices on start,
//! device release on pause, silence on seek-while-paused, and tail-only PCM on
//! resume (zero replay from frame 0).
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use {
    super::{FRAMES, TIMEOUT, cabinet, samples},
    crate::desktop::{ControlledPlaying, PeerControlAdapter, capture},
    moonframe_audio::{
        AudioBackend, BitDepth, CaptureStream, DeviceInfo, PlaybackStream, PreviewPlayer,
        encode_wav,
    },
    moonframe_core::{Action, Data, Request, TextOf, Workspace},
    moonframe_desktop::{
        Error, State,
        transport::{self, Outcome, Peer},
    },
    moonframe_providers::desktop::{
        DesktopHost, DesktopSession, PlaybackControl, PlaybackStatus, Reply,
    },
    std::{
        env, fs,
        path::Path,
        process::Command,
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize, Ordering},
            mpsc,
        },
        time::Instant,
    },
};

const CONTROLLED_CHILD_MODE: &str = "MOONFRAME_TEST_CONTROLLED_PLAYER";
const SEEK_TARGET: usize = 50_000;

struct ControlledSink {
    open: Arc<AtomicUsize>,
    starts: Arc<AtomicUsize>,
    playhead: Arc<AtomicUsize>,
}

struct ControlledStream {
    open: Arc<AtomicUsize>,
    playhead: Arc<AtomicUsize>,
}

impl Drop for ControlledStream {
    fn drop(&mut self) {
        self.open.fetch_sub(1, Ordering::SeqCst);
        let _ = fs::write("stream_open", self.open.load(Ordering::SeqCst).to_string());
    }
}

impl PlaybackStream for ControlledStream {
    fn playhead_frame(&self) -> usize {
        self.playhead.load(Ordering::SeqCst)
    }

    fn levels(&self) -> Vec<f32> {
        vec![]
    }

    fn set_looping(&self, _: bool) {}

    fn finished(&self) -> bool {
        false
    }

    fn problem(&self) -> Option<String> {
        None
    }

    fn stop(self: Box<Self>) {}
}

impl AudioBackend for ControlledSink {
    fn list_inputs(&self) -> Vec<DeviceInfo> {
        vec![]
    }

    fn start_record(&self, _: Option<&str>) -> Result<Box<dyn CaptureStream>, String> {
        panic!("preview must never request microphone access")
    }

    fn start_play(
        &self,
        channels: Vec<Vec<f32>>,
        rate: u32,
        start: usize,
        end: usize,
        looping: bool,
    ) -> Result<Box<dyn PlaybackStream>, String> {
        assert_eq!((rate, end, looping), (48_000, FRAMES, false));
        assert_eq!(channels, [samples()]);
        let nth = self.starts.fetch_add(1, Ordering::SeqCst);
        match nth {
            0 => assert_eq!(start, 0, "first start must begin at frame 0"),
            1 => assert_eq!(
                start, SEEK_TARGET,
                "resume after seek must play only from sought frame, never replay from 0"
            ),
            other => panic!("unexpected start #{other} at frame {start}"),
        }
        self.playhead.store(start, Ordering::SeqCst);
        let now_open = self.open.fetch_add(1, Ordering::SeqCst) + 1;
        fs::write("stream_open", now_open.to_string()).unwrap();
        fs::write("starts", format!("{}:{}", nth + 1, start)).unwrap();
        Ok(Box::new(ControlledStream {
            open: self.open.clone(),
            playhead: self.playhead.clone(),
        }))
    }
}

#[test]
#[ignore = "invoked by the parent fixture with an inherited private socket"]
fn player_controlled_child() {
    if env::var(CONTROLLED_CHILD_MODE).is_err() {
        return;
    }
    let sink = ControlledSink {
        open: Arc::new(AtomicUsize::new(0)),
        starts: Arc::new(AtomicUsize::new(0)),
        playhead: Arc::new(AtomicUsize::new(0)),
    };
    transport::serve_controlled(|bytes| {
        let player = PreviewPlayer::start(&sink, bytes).map_err(|_| "invalid".to_owned())?;
        Ok(ControlledPlaying {
            player,
            backend: sink,
        })
    })
    .unwrap();
}

fn play_controlled_child(
    bytes: &[u8],
    op: &str,
    stop: &AtomicBool,
    on_start: &dyn Fn(Arc<dyn PlaybackControl>),
    on_status: &dyn Fn(PlaybackStatus),
) -> Result<State, Error> {
    let scratch = tempfile::tempdir().unwrap();
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            "desktop::tests::controls::player_controlled_child",
        ])
        .current_dir(scratch.path())
        .env(CONTROLLED_CHILD_MODE, "1");
    let peer = Peer::spawn(&mut command).unwrap();
    let outcome = peer
        .play_controlled(
            op,
            bytes,
            stop,
            |ctrl| on_start(Arc::new(PeerControlAdapter(ctrl))),
            |status| {
                on_status(PlaybackStatus {
                    playing: status.playing,
                    position: status.position,
                    total: status.total,
                    sample_rate: status.sample_rate,
                });
            },
        )
        .unwrap();
    assert_eq!(
        fs::read_to_string(scratch.path().join("stream_open")).unwrap(),
        "0"
    );
    assert_eq!(
        fs::read_to_string(scratch.path().join("starts")).unwrap(),
        format!("2:{SEEK_TARGET}")
    );
    match outcome {
        Outcome::Completed => Ok(State::Completed),
        Outcome::Cancelled => Ok(State::Cancelled),
        Outcome::Unknown => Ok(State::Unknown),
        Outcome::Failed(code) => panic!("unexpected child failure: {code}"),
    }
}

fn dispatch_all(
    ws: &mut Workspace,
    session: &mut DesktopSession,
    tx: &mpsc::Sender<Reply>,
    owner: &str,
    msg: Data,
) {
    ws.dispatch(owner, &Action::Send { to: None, msg });
    for (from, request) in ws.take_requests() {
        match request {
            Request::Window(moonframe_core::WindowRequest::Open { name, .. }) => {
                let _ = ws.prepare_mod_window(&name);
            },
            Request::Desktop(req) => {
                let post = tx.clone();
                session.request(ws, &from, req, move |reply| {
                    let _ = post.send(reply);
                });
            },
            _ => {},
        }
    }
}

fn transport_field(ws: &Workspace, slot: &str, key: &str) -> Option<Data> {
    ws.slot(slot)?.state_field("transport")?.get(key).cloned()
}

fn wait_until(
    ws: &mut Workspace,
    rx: &mpsc::Receiver<Reply>,
    mut check: impl FnMut(&Workspace) -> bool,
) {
    let deadline = Instant::now() + TIMEOUT;
    while !check(ws) {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            panic!("timed out waiting for two-process transport update");
        };
        let reply = rx
            .recv_timeout(rem)
            .unwrap_or_else(|err| panic!("transport reply failed: {err}"));
        reply.deliver(ws);
    }
}

#[test]
fn two_views_control_one_real_child_preview_player_without_replay() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let player = Workspace::open(root.join("examples/player"), false);
    assert!(player.problems().is_empty(), "{:?}", player.problems());
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    fs::write(
        dir.join("Pacific.wav"),
        encode_wav(&[samples()], 48_000, BitDepth::Float32).unwrap(),
    )
    .unwrap();

    let mut ws = cabinet(&root, &dir);
    let host = DesktopHost::player(&player, "browser", capture, |_, _, _, _| {
        unreachable!("controlled play should run")
    })
    .unwrap()
    .with_controlled_play(play_controlled_child);
    let mut session = host.session(&mut ws);
    let (tx, rx) = mpsc::channel();

    // Start playing from Cabinet browser.
    dispatch_all(
        &mut ws,
        &mut session,
        &tx,
        "browser",
        Data::map([
            ("action", "desktop.play".into()),
            ("id", "selection".into()),
        ]),
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "browser", "state") == Some(Data::from("playing"))
            && transport_field(ws, "browser", "duration") == Some(Data::Integer(FRAMES as i64))
    });

    // Detach into `transport` mod window.
    dispatch_all(
        &mut ws,
        &mut session,
        &tx,
        "browser",
        Data::map([("action", "desktop.detach".into())]),
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "transport", "state") == Some(Data::from("playing"))
    });

    // Pause from detached `transport` mod window.
    dispatch_all(
        &mut ws,
        &mut session,
        &tx,
        "transport",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "pause".into()),
        ]),
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "browser", "state") == Some(Data::from("paused"))
            && transport_field(ws, "transport", "state") == Some(Data::from("paused"))
    });

    // Seek from Cabinet browser while paused -> stays paused, both views agree on 50,000.
    dispatch_all(
        &mut ws,
        &mut session,
        &tx,
        "browser",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "seek".into()),
            ("value", Data::Integer(SEEK_TARGET as i64)),
            ("phase", "up".into()),
        ]),
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "browser", "position") == Some(Data::Integer(SEEK_TARGET as i64))
            && transport_field(ws, "transport", "position")
                == Some(Data::Integer(SEEK_TARGET as i64))
    });
    assert!(
        ws.drawn_text(&TextOf::Mod("browser".into()))
            .unwrap()
            .contains("0:01.0")
    );
    assert!(
        ws.drawn_text(&TextOf::Mod("transport".into()))
            .unwrap()
            .contains("0:01.0")
    );

    // Resume from detached `transport` -> child asserts start == SEEK_TARGET (no replay from 0).
    dispatch_all(
        &mut ws,
        &mut session,
        &tx,
        "transport",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "resume".into()),
        ]),
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "browser", "state") == Some(Data::from("playing"))
            && transport_field(ws, "transport", "state") == Some(Data::from("playing"))
    });

    // Stop from browser and verify clean shutdown & device release in child.
    dispatch_all(
        &mut ws,
        &mut session,
        &tx,
        "browser",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "stop".into()),
        ]),
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "browser", "state") == Some(Data::from("cancelled"))
            && transport_field(ws, "transport", "state") == Some(Data::from("cancelled"))
    });
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn real_child_preview_player_seek_to_end_completes_without_hanging() {
    let scratch = tempfile::tempdir().unwrap();
    let wav = encode_wav(&[samples()], 48_000, BitDepth::Float32).unwrap();
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            "desktop::tests::controls::player_controlled_child",
        ])
        .current_dir(scratch.path())
        .env(CONTROLLED_CHILD_MODE, "1");
    let peer = Peer::spawn(&mut command).unwrap();
    let (ctrl_tx, ctrl_rx) = mpsc::channel();
    let (status_tx, status_rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = cancel.clone();

    let worker = std::thread::spawn(move || {
        peer.play_controlled(
            "ctrl.eof",
            &wav,
            &cancel_worker,
            move |ctrl| {
                let _ = ctrl_tx.send(ctrl);
            },
            move |status| {
                let _ = status_tx.send(status);
            },
        )
    });

    let ctrl = ctrl_rx.recv_timeout(TIMEOUT).unwrap();
    let initial = status_rx.recv_timeout(TIMEOUT).unwrap();
    assert!(initial.playing);
    assert_eq!(initial.total, FRAMES as u64);

    // Seeking to the duration while playing drops PreviewPlayer's stream
    // (`playing == false`, `finished() == true`); the child must finish cleanly
    // rather than parking in the paused wait.
    ctrl.seek(FRAMES as u64).unwrap();
    let at_end = status_rx.recv_timeout(TIMEOUT).unwrap();
    assert!(!at_end.playing);
    assert_eq!(at_end.position, FRAMES as u64);

    assert_eq!(worker.join().unwrap().unwrap(), Outcome::Completed);
    assert_eq!(
        fs::read_to_string(scratch.path().join("stream_open")).unwrap(),
        "0"
    );
    assert_eq!(
        fs::read_to_string(scratch.path().join("starts")).unwrap(),
        "1:0"
    );
}
