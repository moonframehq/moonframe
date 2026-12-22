//! Two-view live transport integration tests: Cabinet inline presentation and
//! detached `transport` mod window bound to one single preview audio stream.
//! Covers pause/resume/seek sync, hide (zero redraws), close/unmount, remount,
//! single-mount revoke, read-only denial, unknown version safe fallback, and
//! disconnect/reconnect without replay.
#![cfg(feature = "desktop")]
#![allow(clippy::unwrap_used)]

use {
    moonframe_core::{
        Action, ActionPermission, ActionScope, AppLayer, Data, DesktopRequest, Request, Roots,
        TextOf, Workspace,
    },
    moonframe_desktop::{Error, State},
    moonframe_providers::{
        desktop::{DesktopHost, DesktopSession, PlaybackControl, PlaybackStatus, Reply, Selection},
        from_json,
    },
    serde_json::json,
    std::{
        path::Path,
        sync::{
            Arc, Condvar, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    },
};

const TIMEOUT: Duration = Duration::from_secs(5);
const TOTAL: u64 = 144_000;
const RATE: u32 = 48_000;

struct FakeStream {
    playing: bool,
    position: u64,
    cancelled: bool,
    disconnected: bool,
    open_streams: usize,
    starts: Vec<u64>,
    changed: bool,
}

struct FakeRuntime {
    inner: Mutex<FakeStream>,
    wake: Condvar,
}

static RUNTIME: Mutex<Option<Arc<FakeRuntime>>> = Mutex::new(None);
static DISCONNECT_ON_NEXT_CMD: AtomicBool = AtomicBool::new(false);
static LAUNCHES: AtomicUsize = AtomicUsize::new(0);
static SERIAL: Mutex<()> = Mutex::new(());

struct FakeControl(Arc<FakeRuntime>);

impl PlaybackControl for FakeControl {
    fn pause(&self) -> Result<(), Error> {
        let mut s = self.0.inner.lock().unwrap();
        if DISCONNECT_ON_NEXT_CMD.swap(false, Ordering::SeqCst) {
            s.disconnected = true;
            s.open_streams = 0;
            self.0.wake.notify_all();
            return Ok(());
        }
        if s.playing {
            s.playing = false;
            s.open_streams = 0;
            s.changed = true;
            self.0.wake.notify_all();
        }
        Ok(())
    }

    fn resume(&self) -> Result<(), Error> {
        let mut s = self.0.inner.lock().unwrap();
        if !s.playing && !s.cancelled && !s.disconnected {
            s.playing = true;
            s.open_streams = 1;
            let pos = s.position;
            s.starts.push(pos);
            s.changed = true;
            self.0.wake.notify_all();
        }
        Ok(())
    }

    fn seek(&self, frame: u64) -> Result<(), Error> {
        let mut s = self.0.inner.lock().unwrap();
        s.position = frame.min(TOTAL);
        if s.playing {
            let pos = s.position;
            s.starts.push(pos);
        }
        s.changed = true;
        self.0.wake.notify_all();
        Ok(())
    }

    fn cancel(&self) {
        let mut s = self.0.inner.lock().unwrap();
        s.cancelled = true;
        s.playing = false;
        s.open_streams = 0;
        self.0.wake.notify_all();
    }
}

fn controlled_play(
    _bytes: &[u8],
    _op: &str,
    stop: &AtomicBool,
    on_start: &dyn Fn(Arc<dyn PlaybackControl>),
    on_status: &dyn Fn(PlaybackStatus),
) -> Result<State, Error> {
    LAUNCHES.fetch_add(1, Ordering::SeqCst);
    let rt = Arc::new(FakeRuntime {
        inner: Mutex::new(FakeStream {
            playing: true,
            position: 12_000,
            cancelled: false,
            disconnected: false,
            open_streams: 1,
            starts: vec![0],
            changed: false,
        }),
        wake: Condvar::new(),
    });
    *RUNTIME.lock().unwrap() = Some(rt.clone());
    on_start(Arc::new(FakeControl(rt.clone())));
    on_status(PlaybackStatus {
        playing: true,
        position: 12_000,
        total: TOTAL,
        sample_rate: RATE,
    });

    let mut guard = rt.inner.lock().unwrap();
    loop {
        if guard.disconnected {
            return Ok(State::Unknown);
        }
        if guard.cancelled || stop.load(Ordering::Acquire) {
            guard.playing = false;
            guard.open_streams = 0;
            return Ok(State::Cancelled);
        }
        if guard.changed {
            guard.changed = false;
            let status = PlaybackStatus {
                playing: guard.playing,
                position: guard.position,
                total: TOTAL,
                sample_rate: RATE,
            };
            drop(guard);
            on_status(status);
            guard = rt.inner.lock().unwrap();
            continue;
        }
        let (next, _) = rt
            .wake
            .wait_timeout(guard, Duration::from_millis(20))
            .unwrap();
        guard = next;
    }
}

fn push_position(frame: u64) {
    let rt = RUNTIME.lock().unwrap().clone().unwrap();
    let mut s = rt.inner.lock().unwrap();
    s.position = frame.min(TOTAL);
    s.changed = true;
    rt.wake.notify_all();
}

fn fake_capture(_ws: &Workspace, _from: &str, _ticket: &str) -> Result<Selection, Error> {
    Ok(Selection {
        revision: 42,
        read: Box::new(|_| Ok(vec![0u8; 64])),
    })
}

fn cabinet_workspace() -> (tempfile::TempDir, Workspace) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let profile = tempfile::tempdir().unwrap();
    let roots = Roots::profile(
        root.join("app"),
        [],
        Some(AppLayer {
            path: root.join("examples/cabinet"),
            keep: Vec::new(),
        }),
        None,
        profile.path().to_owned(),
    );
    let mut ws = Workspace::open_for_window(roots, false, None, Default::default());
    let fs = from_json(&json!({
        "path": "/samples",
        "home": "/samples",
        "directories": {
            "/samples": {
                "revision": 42,
                "total": 1,
                "entries": [
                    { "name": "Pacific.wav", "path": "/samples/Pacific.wav", "id": "abc", "dir": false }
                ]
            }
        }
    }))
    .unwrap();
    ws.set_host("fs", fs);
    ws.send(
        "browser",
        "browser",
        Data::map([
            ("pick", Data::from("/samples/Pacific.wav")),
            ("index", Data::Integer(1)),
        ]),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.take_requests();
    (profile, ws)
}

fn drain_replies(ws: &mut Workspace, rx: &mpsc::Receiver<Reply>, wait: Duration) -> usize {
    let mut count = 0;
    let deadline = Instant::now() + wait;
    while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(rem) {
            Ok(reply) => {
                if reply.deliver(ws) {
                    count += 1;
                }
            },
            Err(_) => break,
        }
    }
    count
}

fn wait_until(
    ws: &mut Workspace,
    rx: &mpsc::Receiver<Reply>,
    mut predicate: impl FnMut(&Workspace) -> bool,
) {
    let deadline = Instant::now() + TIMEOUT;
    while !predicate(ws) {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            panic!("timed out waiting for expected transport state");
        };
        let reply = rx
            .recv_timeout(rem)
            .unwrap_or_else(|err| panic!("transport reply failed: {err}"));
        reply.deliver(ws);
    }
}

fn dispatch_desktop(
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

#[test]
fn two_views_pause_seek_hide_close_remount_revoke_and_reconnect() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let player = Workspace::open(root.join("examples/player"), false);
    assert!(player.problems().is_empty(), "{:?}", player.problems());
    assert_eq!(player.desktop_components().len(), 1);

    let (_profile, mut ws) = cabinet_workspace();
    let host = DesktopHost::player(&player, "browser", fake_capture, |_, _, _, _| {
        unreachable!("controlled play should be active")
    })
    .unwrap()
    .with_controlled_play(controlled_play);
    let mut session = host.session(&mut ws);
    let (tx, rx) = mpsc::channel();

    // 1. Play Pacific.wav from Cabinet browser.
    dispatch_desktop(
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
            && transport_field(ws, "browser", "duration") == Some(Data::Integer(TOTAL as i64))
    });
    assert_eq!(
        transport_field(&ws, "browser", "position"),
        Some(Data::Integer(12_000))
    );

    // 2. Detach controls into `transport` mod window -> same stream, same position.
    dispatch_desktop(
        &mut ws,
        &mut session,
        &tx,
        "browser",
        Data::map([("action", "desktop.detach".into())]),
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "transport", "state") == Some(Data::from("playing"))
            && transport_field(ws, "transport", "position") == Some(Data::Integer(12_000))
    });
    assert_eq!(
        transport_field(&ws, "browser", "op"),
        transport_field(&ws, "transport", "op")
    );

    // 3. Pause from the detached `transport` mod window -> both views agree, audio stream closed.
    dispatch_desktop(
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
    {
        let rt = RUNTIME.lock().unwrap().clone().unwrap();
        assert_eq!(rt.inner.lock().unwrap().open_streams, 0);
    }

    // 4. Seek to 72,000 (1.5s) from original Cabinet browser while paused -> silent, both views agree!
    dispatch_desktop(
        &mut ws,
        &mut session,
        &tx,
        "browser",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "seek".into()),
            ("value", Data::Integer(72_000)),
            ("phase", "up".into()),
        ]),
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "browser", "position") == Some(Data::Integer(72_000))
            && transport_field(ws, "transport", "position") == Some(Data::Integer(72_000))
    });
    assert_eq!(
        transport_field(&ws, "browser", "state"),
        Some(Data::from("paused"))
    );
    assert_eq!(
        transport_field(&ws, "transport", "state"),
        Some(Data::from("paused"))
    );
    assert!(
        ws.drawn_text(&TextOf::Mod("browser".into()))
            .unwrap()
            .contains("0:01.5 / 0:03.0")
    );
    assert!(
        ws.drawn_text(&TextOf::Mod("transport".into()))
            .unwrap()
            .contains("0:01.5 / 0:03.0")
    );
    {
        let rt = RUNTIME.lock().unwrap().clone().unwrap();
        let inner = rt.inner.lock().unwrap();
        assert_eq!(inner.open_streams, 0);
        assert_eq!(inner.starts, vec![0]);
    }

    // 5. Resume from detached `transport` -> plays from 72,000 only (no replay from 0).
    dispatch_desktop(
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
    {
        let rt = RUNTIME.lock().unwrap().clone().unwrap();
        let inner = rt.inner.lock().unwrap();
        assert_eq!(inner.open_streams, 1);
        assert_eq!(inner.starts, vec![0, 72_000]);
    }

    // 6. Hide `transport` view -> progress updates produce ZERO deliveries / redraws to `transport`.
    dispatch_desktop(
        &mut ws,
        &mut session,
        &tx,
        "transport",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "visibility".into()),
        ]),
    );
    drain_replies(&mut ws, &rx, Duration::from_millis(30));
    let scope = ActionScope {
        namespace: None,
        permission: ActionPermission::Read,
    };
    let hidden_rev = ws.view_actions("transport", scope).unwrap().revision;
    push_position(96_000);
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "browser", "position") == Some(Data::Integer(96_000))
    });
    drain_replies(&mut ws, &rx, Duration::from_millis(40));
    assert_eq!(
        ws.view_actions("transport", scope).unwrap().revision,
        hidden_rev
    );
    assert_eq!(
        transport_field(&ws, "transport", "position"),
        Some(Data::Integer(72_000))
    );

    // Focusing/re-triggering Controls Window while detached controls are hidden
    // reuses the hidden mount with ZERO replies/redraws, and subsequent progress
    // updates must remain suppressed until the user clicks Show.
    let hidden_mount = transport_field(&ws, "transport", "mount").unwrap();
    dispatch_desktop(
        &mut ws,
        &mut session,
        &tx,
        "browser",
        Data::map([("action", "desktop.detach".into())]),
    );
    drain_replies(&mut ws, &rx, Duration::from_millis(30));
    assert_eq!(
        ws.view_actions("transport", scope).unwrap().revision,
        hidden_rev
    );
    assert_eq!(
        transport_field(&ws, "transport", "mount"),
        Some(hidden_mount)
    );
    push_position(102_000);
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "browser", "position") == Some(Data::Integer(102_000))
    });
    drain_replies(&mut ws, &rx, Duration::from_millis(40));
    assert_eq!(
        ws.view_actions("transport", scope).unwrap().revision,
        hidden_rev
    );
    assert_eq!(
        transport_field(&ws, "transport", "position"),
        Some(Data::Integer(72_000))
    );

    // Unhide -> receives ONE coalesced snapshot at 102,000 immediately.
    dispatch_desktop(
        &mut ws,
        &mut session,
        &tx,
        "transport",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "visibility".into()),
        ]),
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "transport", "position") == Some(Data::Integer(102_000))
    });

    // 7. Close/unmount `transport` -> playback continues, browser unaffected.
    let stale = ws
        .slot("transport")
        .unwrap()
        .state_field("transport")
        .unwrap()
        .clone();
    session.unmount_owner("transport");
    push_position(108_000);
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "browser", "position") == Some(Data::Integer(108_000))
    });
    assert_eq!(
        transport_field(&ws, "transport", "position"),
        Some(Data::Integer(102_000))
    );

    // 8. Remount `transport` -> syncs to 108,000 without restarting audio.
    dispatch_desktop(
        &mut ws,
        &mut session,
        &tx,
        "browser",
        Data::map([("action", "desktop.detach".into())]),
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "transport", "position") == Some(Data::Integer(108_000))
    });
    let transport_mount = transport_field(&ws, "transport", "mount")
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap();

    // An in-flight snapshot from the replaced mount arrives after the new mount.
    assert!(ws.reply_desktop(
        "transport",
        ws.desktop_generation("transport").unwrap(),
        Data::map([("desktop", Data::map([("transport", stale)]))]),
    ));
    assert_eq!(
        transport_field(&ws, "transport", "mount"),
        Some(Data::from(transport_mount.as_str()))
    );

    // 9. Revoke only `transport` mount -> transport gets denied/unavailable, browser & audio stay live.
    assert!(session.revoke_mount(&transport_mount));
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "transport", "state") == Some(Data::from("unavailable"))
            && transport_field(ws, "transport", "code") == Some(Data::from("denied"))
    });
    assert_eq!(
        transport_field(&ws, "browser", "state"),
        Some(Data::from("playing"))
    );

    // 10. Simulate player disconnect on pause -> browser sees `unknown`, no automatic replay.
    let launches_before = LAUNCHES.load(Ordering::SeqCst);
    DISCONNECT_ON_NEXT_CMD.store(true, Ordering::SeqCst);
    dispatch_desktop(
        &mut ws,
        &mut session,
        &tx,
        "browser",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "pause".into()),
        ]),
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "browser", "state") == Some(Data::from("unknown"))
    });
    assert_eq!(LAUNCHES.load(Ordering::SeqCst), launches_before);

    // 11. Unknown schema version renders safe unavailable presentation in `transport`.
    let transport_gen = ws.desktop_generation("transport").unwrap();
    let unknown_v = Data::map([(
        "desktop",
        Data::map([(
            "transport",
            Data::map([
                ("mount", "m-v99".into()),
                ("op", "op-v99".into()),
                ("seq", "99".into()),
                ("version", Data::Integer(99)),
                ("state", "playing".into()),
                ("position", Data::Integer(0)),
                ("duration", Data::Integer(100)),
                ("sample_rate", Data::Integer(48_000)),
            ]),
        )]),
    )]);
    assert!(ws.reply_desktop("transport", transport_gen, unknown_v));
    assert!(
        ws.drawn_text(&TextOf::Mod("transport".into()))
            .unwrap()
            .contains("unsupported version 99")
    );
}

#[test]
fn read_only_mount_receives_state_and_denies_mutations() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let player = Workspace::open(root.join("examples/player"), false);
    let (_profile, mut ws) = cabinet_workspace();
    let host = DesktopHost::player(
        &player,
        "browser",
        fake_capture,
        |_, _, _, _| unreachable!(),
    )
    .unwrap()
    .with_controlled_play(controlled_play);
    let mut session = host.session(&mut ws);
    let (tx, rx) = mpsc::channel();

    dispatch_desktop(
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
    });
    let op = transport_field(&ws, "browser", "op")
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap();

    // Open transport mod window and mount it read-only.
    let _ = ws.prepare_mod_window("transport");
    let browser_gen = ws.desktop_generation("browser").unwrap();
    let post = tx.clone();
    session.request(
        &ws,
        "browser",
        DesktopRequest::Mount {
            component: "player.transport".into(),
            op: op.clone(),
            target: Some("transport".into()),
            read_only: true,
            generation: browser_gen,
        },
        move |reply| {
            let _ = post.send(reply);
        },
    );
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "transport", "state") == Some(Data::from("playing"))
    });
    let ro_mount = transport_field(&ws, "transport", "mount")
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap();

    // Attempting to pause from the read-only mount is denied without pausing audio.
    let transport_gen = ws.desktop_generation("transport").unwrap();
    // The viewer cannot upgrade the read-only grant by remounting itself.
    let (attempt, result) = mpsc::channel();
    session.request(
        &ws,
        "transport",
        DesktopRequest::Mount {
            component: "player.transport".into(),
            op,
            target: None,
            read_only: false,
            generation: transport_gen,
        },
        move |reply| {
            attempt.send(reply).unwrap();
        },
    );
    result.recv_timeout(TIMEOUT).unwrap().deliver(&mut ws);
    assert_eq!(
        transport_field(&ws, "transport", "code"),
        Some(Data::from("denied"))
    );
    let (post, refused) = mpsc::channel();
    session.request(
        &ws,
        "transport",
        DesktopRequest::Control {
            mount: ro_mount.clone(),
            command: "pause".into(),
            frame: None,
            generation: transport_gen,
        },
        move |reply| {
            let _ = post.send(reply);
        },
    );
    refused.recv_timeout(TIMEOUT).unwrap().deliver(&mut ws);
    assert_eq!(
        transport_field(&ws, "transport", "code"),
        Some(Data::from("denied"))
    );
    assert_eq!(
        transport_field(&ws, "transport", "mount"),
        Some(Data::from(ro_mount.as_str()))
    );
    assert_eq!(
        transport_field(&ws, "browser", "state"),
        Some(Data::from("playing"))
    );

    // A hidden viewer must learn the final outcome when it is shown again.
    drain_replies(&mut ws, &rx, Duration::from_millis(20));
    let visibility = |session: &mut DesktopSession, ws: &Workspace, visible| {
        let post = tx.clone();
        session.request(
            ws,
            "transport",
            DesktopRequest::Visibility {
                mount: ro_mount.clone(),
                visible,
                generation: transport_gen,
            },
            move |reply| {
                post.send(reply).unwrap();
            },
        );
    };
    visibility(&mut session, &ws, false);
    // Stop cleanly.
    dispatch_desktop(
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
    });
    assert_ne!(
        transport_field(&ws, "transport", "state"),
        Some(Data::from("cancelled"))
    );
    visibility(&mut session, &ws, true);
    wait_until(&mut ws, &rx, |ws| {
        transport_field(ws, "transport", "state") == Some(Data::from("cancelled"))
    });
}
