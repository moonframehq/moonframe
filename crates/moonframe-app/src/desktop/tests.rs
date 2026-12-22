//! Headless Cabinet to Player, from a real listing to a private child process.
//! Only the output device is fake. The child checks every decoded PCM sample.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use {
    super::{Playing, capture},
    moonframe_audio::{
        AudioBackend, BitDepth, CaptureStream, DeviceInfo, PlaybackStream, PreviewPlayer,
        encode_wav,
    },
    moonframe_core::{Action, AppLayer, Data, DesktopRequest, Request, Roots, Workspace},
    moonframe_desktop::{
        Error, State,
        transport::{self, Outcome, Peer},
    },
    moonframe_providers::{
        Event, Handle,
        desktop::{DesktopHost, DesktopSession, Reply},
        from_json,
    },
    serde_json::json,
    std::{
        env, fs,
        path::Path,
        process::Command,
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    },
};

mod controls;
mod drop;

const TIMEOUT: Duration = Duration::from_secs(15);
const FRAMES: usize = 100_000;
const CHILD_MODE: &str = "MOONFRAME_TEST_PLAYER_MODE";
static LAUNCHES: AtomicUsize = AtomicUsize::new(0);

fn samples() -> Vec<f32> {
    (0..FRAMES)
        .map(|index| [0.25, -0.75, 0.5, -0.125][index % 4])
        .collect()
}

struct Sink {
    wait_for_cancel: bool,
}

impl AudioBackend for Sink {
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
        assert_eq!((rate, start, end, looping), (48_000, 0, FRAMES, false));
        assert_eq!(channels, [samples()]);
        // Per-child private scratch directory. A second start fails immediately.
        fs::File::create_new("started").unwrap();
        Ok(Box::new(Sink {
            wait_for_cancel: self.wait_for_cancel,
        }))
    }
}

impl PlaybackStream for Sink {
    fn playhead_frame(&self) -> usize {
        0
    }

    fn levels(&self) -> Vec<f32> {
        vec![]
    }

    fn set_looping(&self, _: bool) {}

    fn finished(&self) -> bool {
        !self.wait_for_cancel
    }

    fn problem(&self) -> Option<String> {
        None
    }

    fn stop(self: Box<Self>) {
        fs::rename("started", "stopped").unwrap();
    }
}

#[test]
#[ignore = "invoked by the parent fixture with an inherited private socket"]
fn player_child() {
    let Ok(mode) = env::var(CHILD_MODE) else {
        return;
    };
    let sink = Sink {
        wait_for_cancel: mode == "cancel",
    };
    transport::serve(|bytes| {
        PreviewPlayer::start(&sink, bytes)
            .map(Playing)
            .map_err(|_| "invalid".into())
    })
    .unwrap();
}

fn play<const CANCEL: bool>(
    bytes: &[u8],
    op: &str,
    stop: &AtomicBool,
    started: &dyn Fn(),
) -> Result<State, Error> {
    LAUNCHES.fetch_add(1, Ordering::Relaxed);
    play_peer::<CANCEL>(bytes, op, stop, started)
}

fn play_peer<const CANCEL: bool>(
    bytes: &[u8],
    op: &str,
    stop: &AtomicBool,
    started: &dyn Fn(),
) -> Result<State, Error> {
    let scratch = tempfile::tempdir().unwrap();
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args(["--ignored", "--exact", "desktop::tests::player_child"])
        .current_dir(scratch.path())
        .env(
            CHILD_MODE,
            if CANCEL {
                "cancel"
            } else {
                "finish"
            },
        );
    let peer = Peer::spawn(&mut command).unwrap();
    let outcome = peer.play(op, bytes, stop, started).unwrap();
    // A confirmed terminal reply must follow release of the device in the child.
    assert!(scratch.path().join("stopped").is_file(), "{outcome:?}");
    match outcome {
        Outcome::Completed => Ok(State::Completed),
        Outcome::Cancelled => Ok(State::Cancelled),
        other => panic!("unexpected peer outcome {other:?}"),
    }
}

fn cabinet(root: &Path, dir: &Path) -> Workspace {
    let (tx, rx) = mpsc::channel();
    let settings = from_json(&json!({
        "start": dir,
        "writers": ["browser"],
        "file_exchange": "browser",
    }))
    .unwrap();
    let host = Handle::new(
        "fs",
        dir,
        settings,
        Arc::new(move |event| {
            if let Event::Published { data, .. } = event {
                let _ = tx.send(data);
            }
        }),
    );
    let mut provider = moonframe_fs::native();
    provider.start(&host).unwrap();
    let deadline = Instant::now() + TIMEOUT;
    let snapshot = loop {
        let snapshot = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        let Some(listing) = snapshot
            .get("directories")
            .and_then(|d| d.get(dir.to_str().unwrap()))
        else {
            continue;
        };
        if listing.get("partial").and_then(Data::as_bool) == Some(false)
            && let Some(Data::VirtualList(rows)) = listing.get("entries")
            && rows.get(0).is_some()
        {
            break snapshot;
        }
    };
    let roots = Roots::bundled(root.join("app"), vec![], AppLayer {
        path: root.join("examples/cabinet"),
        keep: vec![],
    });
    let mut ws = Workspace::open_with(roots, false, None);
    ws.set_host("fs", snapshot);
    ws.send("browser", "browser", "move-down".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws
}

fn action(ws: &mut Workspace, name: &str) -> DesktopRequest {
    ws.dispatch("browser", &Action::Send {
        to: None,
        msg: Data::map([("action", name.into()), ("id", "selection".into())]),
    });
    let mut requests = ws
        .take_requests()
        .into_iter()
        .filter_map(|(owner, request)| {
            if let Request::Desktop(request) = request {
                assert_eq!(owner, "browser");
                Some(request)
            } else {
                None
            }
        });
    let request = requests.next().unwrap();
    assert!(requests.next().is_none());
    request
}

fn send(
    session: &mut DesktopSession,
    ws: &Workspace,
    request: DesktopRequest,
) -> mpsc::Receiver<Reply> {
    let (tx, rx) = mpsc::channel();
    session.request(ws, "browser", request, move |reply| {
        let _ = tx.send(reply);
    });
    rx
}

fn delivered(ws: &mut Workspace, replies: &mpsc::Receiver<Reply>, state: &str) -> Data {
    assert!(replies.recv_timeout(TIMEOUT).unwrap().deliver(ws));
    let playing = ws.slot("browser").unwrap().state_field("playing").unwrap();
    assert_eq!(
        playing.get("state").and_then(Data::as_str),
        Some(state),
        "{playing:?}"
    );
    playing
}

#[test]
fn cabinet_plays_one_revision_in_a_child_and_can_stop_it() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let player = Workspace::open(root.join("examples/player"), false);
    assert!(player.problems().is_empty(), "{:?}", player.problems());
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let file = dir.join("Pacific.wav");
    fs::write(
        &file,
        encode_wav(&[samples()], 48_000, BitDepth::Float32).unwrap(),
    )
    .unwrap();
    let mut ws = cabinet(&root, &dir);
    for cancel in [false, true] {
        let host = DesktopHost::player(
            &player,
            "browser",
            capture,
            if cancel {
                play::<true>
            } else {
                play::<false>
            },
        )
        .unwrap();
        let mut session = host.session(&mut ws);
        let request = action(&mut ws, "desktop.play");
        let replies = send(&mut session, &ws, request.clone());
        let accepted = delivered(&mut ws, &replies, "accepted");
        delivered(&mut ws, &replies, "running");
        if cancel {
            let stop = action(&mut ws, "desktop.cancel");
            assert!(matches!(&stop, DesktopRequest::Cancel { op, .. }
                if Some(op.as_str()) == accepted.get("op").and_then(Data::as_str)));
            send(&mut session, &ws, stop);
        }
        let state = if cancel {
            "cancelled"
        } else {
            "completed"
        };
        let terminal = delivered(&mut ws, &replies, state);
        assert_eq!(terminal.get("op"), accepted.get("op"));
        assert_eq!(terminal.get("busy").and_then(Data::as_bool), Some(false));
        let retry = send(&mut session, &ws, request);
        assert!(retry.recv_timeout(TIMEOUT).unwrap().deliver(&mut ws));
    }
    assert_eq!(LAUNCHES.load(Ordering::Relaxed), 2);

    // A reload replaces the browser, even without a new user action. The
    // child releases its stream before confirming Stop, and the replacement
    // browser must never receive that old operation's final message.
    let mut reloaded = cabinet(&root, &dir);
    let host = DesktopHost::player(&player, "browser", capture, play::<true>).unwrap();
    let mut session = host.session(&mut reloaded);
    let request = action(&mut reloaded, "desktop.play");
    let replies = send(&mut session, &reloaded, request);
    delivered(&mut reloaded, &replies, "accepted");
    delivered(&mut reloaded, &replies, "running");
    reloaded.reload();
    assert!(
        !replies
            .recv_timeout(TIMEOUT)
            .unwrap()
            .deliver(&mut reloaded)
    );
    let launches = LAUNCHES.load(Ordering::Relaxed);

    // The browser still has its original projection. A same-name replacement
    // before the worker snapshots the selection must fail before spawn.
    fs::rename(&file, dir.join("old.wav")).unwrap();
    fs::write(
        file,
        encode_wav(&[vec![0.0; FRAMES]], 48_000, BitDepth::Float32).unwrap(),
    )
    .unwrap();
    let host = DesktopHost::player(&player, "browser", capture, play::<false>).unwrap();
    let mut session = host.session(&mut ws);
    let request = action(&mut ws, "desktop.play");
    let replies = send(&mut session, &ws, request);
    delivered(&mut ws, &replies, "accepted");
    let failed = delivered(&mut ws, &replies, "failed");
    assert_eq!(failed.get("code").and_then(Data::as_str), Some("stale"));
    assert_eq!(LAUNCHES.load(Ordering::Relaxed), launches);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
