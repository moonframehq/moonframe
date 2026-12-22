//! Renderer boundary tests with actual Luau modules and a synthetic player.
//! No file is opened, no audio device is used and no system drag is synthesized.
#![cfg(feature = "desktop")]
#![allow(clippy::unwrap_used)]

use {
    moonframe_core::{Action, Data, DesktopRequest, Request, SHELL, Workspace},
    moonframe_desktop::{Error, State},
    moonframe_providers::desktop::{DesktopHost, DesktopSession, Reply, Selection},
    std::{
        fs,
        path::{Path, PathBuf},
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
            mpsc::{self, Receiver},
        },
        time::Duration,
    },
};

const TIMEOUT: Duration = Duration::from_secs(10);
const PLAY: &str = "audio.play-object";
const PLAYER: &str = r#"
return mod {
    desktop = { commands = { {
        id = "audio.play-object", title_key = "player.play", scope = "app",
        accepts = { kind = "audio", representation = "audio/wav" }, effect = "preview",
    } } },
    init = function() return {} end,
    update = function(state, msg)
        if msg == "stop" and state.active then
            return state, { { to = "app:desktop", msg = {
                method = "cancel", request = state.active.request, op = state.active.op,
            } } }
        elseif msg.desktop then
            state.reply = msg.desktop
            if msg.desktop.state == "accepted" then state.active = msg.desktop end
        end
    end,
    view = function() return ui.mount "browser" end,
}
"#;

fn open() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("mods/browser")).unwrap();
    fs::write(dir.path().join("main.luau"), PLAYER).unwrap();
    fs::write(
        dir.path().join("mods/browser/main.luau"),
        r#"
        return mod {
            init = function() return {} end,
            update = function(state, msg) state.reply = msg.desktop end,
            view = function() return ui.text "Browser" end,
        }
    "#,
    )
    .unwrap();
    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

fn host(ws: &Workspace, capture: fn(&Path) -> Result<Selection, Error>) -> DesktopHost {
    DesktopHost::player(
        ws,
        "browser",
        |_, _, _| panic!("unexpected Cabinet request"),
        |bytes, _, _, started| {
            assert_eq!(bytes, b"fixture");
            started();
            Ok(State::Completed)
        },
    )
    .unwrap()
    .with_player_drop(
        ws.slot(SHELL).unwrap().source().unwrap().to_owned(),
        capture,
    )
}

fn capture(path: &Path) -> Result<Selection, Error> {
    assert_eq!(path.file_name().unwrap(), "private.WAV");
    let caller = std::thread::current().id();
    Ok(Selection {
        revision: 1,
        read: Box::new(move |_| {
            assert_ne!(caller, std::thread::current().id());
            Ok(b"fixture".to_vec())
        }),
    })
}

fn drop_to(
    session: &mut DesktopSession,
    ws: &Workspace,
    owner: &str,
    command: &str,
    paths: &[PathBuf],
) -> Receiver<Reply> {
    let (tx, rx) = mpsc::channel();
    session.drop_files(
        ws,
        owner,
        ws.desktop_generation(owner).unwrap(),
        command,
        paths,
        move |event| {
            let _ = tx.send(event);
        },
    );
    rx
}

fn receive(ws: &mut Workspace, rx: &Receiver<Reply>, owner: &str, state: &str) -> Data {
    assert!(rx.recv_timeout(TIMEOUT).unwrap().deliver(ws));
    let reply = ws.slot(owner).unwrap().state_field("reply").unwrap();
    assert_eq!(
        reply.get("state").and_then(Data::as_str),
        Some(state),
        "{reply:?}"
    );
    assert!(!format!("{reply:?}").contains("private.WAV"));
    assert!(reply.get("paths").is_none() && reply.get("ticket").is_none());
    reply
}

fn failed(ws: &mut Workspace, rx: &Receiver<Reply>, owner: &str, error: Error) {
    let reply = receive(ws, rx, owner, "failed");
    assert_eq!(reply.get("code").and_then(Data::as_str), Some(error.code()));
}

fn features(ws: &Workspace) -> &Data {
    ws.host_value("desktop").unwrap().get("features").unwrap()
}

#[test]
fn drops_recheck_installed_source_and_contract_and_never_accept_a_ticket() {
    let (dir, mut player) = open();
    let (_other, mut copy) = open();
    let host = host(&player, |_| panic!("invalid request reached capture"));
    let mut session = host.session(&mut player);
    let mut other = host.session(&mut copy);
    let file = dir.path().join("private.WAV");
    let files = std::slice::from_ref(&file);
    assert_eq!(
        features(&player).get("drop_playback"),
        Some(&Data::Bool(true))
    );
    assert!(features(&player).get("playback").is_none());
    assert!(features(&copy).get("drop_playback").is_none());
    assert_eq!(features(&copy).get("playback"), Some(&Data::Bool(true)));
    let denied = drop_to(&mut other, &copy, SHELL, PLAY, files);
    failed(&mut copy, &denied, SHELL, Error::Denied);
    let denied = drop_to(&mut session, &player, "browser", PLAY, files);
    failed(&mut player, &denied, "browser", Error::Denied);
    for owner in [SHELL, "browser"] {
        let (tx, rx) = mpsc::channel();
        session.request(
            &player,
            owner,
            DesktopRequest::Choose {
                generation: player.desktop_generation(owner).unwrap(),
                request: "fake".into(),
                command: PLAY.into(),
                ticket: "private.WAV".into(),
            },
            move |event| tx.send(event).unwrap(),
        );
        failed(&mut player, &rx, owner, Error::Denied);
    }
    for (command, paths, error) in [
        ("audio.other", files, Error::Denied),
        (PLAY, &[][..], Error::Invalid),
        (PLAY, &[file.clone(), file.clone()][..], Error::Invalid),
        (PLAY, &[PathBuf::from("private.WAV")][..], Error::Denied),
        (
            PLAY,
            &[dir.path().join("../private.WAV")][..],
            Error::Denied,
        ),
        (
            PLAY,
            &[dir.path().join("private.WAV.txt")][..],
            Error::Unsupported,
        ),
    ] {
        let rx = drop_to(&mut session, &player, SHELL, command, paths);
        failed(&mut player, &rx, SHELL, error);
    }
    fs::write(
        dir.path().join("main.luau"),
        PLAYER.replace("audio/wav", "audio/flac"),
    )
    .unwrap();
    player.reload();
    let rx = drop_to(&mut session, &player, SHELL, PLAY, files);
    failed(&mut player, &rx, SHELL, Error::Denied);
    let _new = host.session(&mut player);
    assert!(features(&player).get("drop_playback").is_none());
}

#[test]
fn busy_drop_preserves_cancel_of_the_admitted_operation() {
    static CAPTURES: AtomicUsize = AtomicUsize::new(0);
    static RELEASE: Mutex<Option<Receiver<()>>> = Mutex::new(None);
    let (tx, rx) = mpsc::channel();
    *RELEASE.lock().unwrap() = Some(rx);
    let (dir, mut ws) = open();
    let host = DesktopHost::player(
        &ws,
        "browser",
        |_, _, _| unreachable!(),
        |_, _, stop, started| {
            started();
            RELEASE
                .lock()
                .unwrap()
                .take()
                .unwrap()
                .recv_timeout(TIMEOUT)
                .unwrap();
            assert!(stop.load(Ordering::Acquire));
            Ok(State::Cancelled)
        },
    )
    .unwrap()
    .with_player_drop(dir.path().join("main.luau"), |path| {
        CAPTURES.fetch_add(1, Ordering::Relaxed);
        capture(path)
    });
    let mut session = host.session(&mut ws);
    let files = [dir.path().join("private.WAV")];
    let rx = drop_to(&mut session, &ws, SHELL, PLAY, &files);
    let first = receive(&mut ws, &rx, SHELL, "accepted");
    receive(&mut ws, &rx, SHELL, "running");
    let busy = drop_to(&mut session, &ws, SHELL, PLAY, &files);
    failed(&mut ws, &busy, SHELL, Error::Busy);
    assert_eq!(CAPTURES.load(Ordering::Relaxed), 1);
    ws.dispatch(SHELL, &Action::Send {
        to: None,
        msg: "stop".into(),
    });
    let [(from, Request::Desktop(cancel))] = &ws.take_requests()[..] else {
        unreachable!()
    };
    assert_eq!(from, SHELL);
    session.request(&ws, from, cancel.clone(), |_| unreachable!());
    tx.send(()).unwrap();
    let last = receive(&mut ws, &rx, SHELL, "cancelled");
    assert_eq!(last.get("op"), first.get("op"));
    assert_eq!(last.get("request"), first.get("request"));
}

#[test]
fn reload_cancels_an_inflight_drop_and_invalidates_its_original_target() {
    static READ: Mutex<Option<(mpsc::Sender<()>, Receiver<()>)>> = Mutex::new(None);
    let (entered, reading) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    *READ.lock().unwrap() = Some((entered, resume));
    let (dir, mut ws) = open();
    let host = host(&ws, |path| {
        let mut selected = capture(path)?;
        if let Some((entered, resume)) = READ.lock().unwrap().take() {
            selected.read = Box::new(move |stop| {
                entered.send(()).unwrap();
                resume.recv_timeout(TIMEOUT).unwrap();
                assert!(stop.load(Ordering::Acquire));
                Ok(b"fixture".to_vec())
            });
        }
        Ok(selected)
    });
    let mut session = host.session(&mut ws);
    let old = ws.desktop_generation(SHELL).unwrap();
    let files = [dir.path().join("private.WAV")];
    let rx = drop_to(&mut session, &ws, SHELL, PLAY, &files);
    let first = receive(&mut ws, &rx, SHELL, "accepted");
    reading.recv_timeout(TIMEOUT).unwrap();
    fs::write(dir.path().join("main.luau"), format!("{PLAYER}\n-- new")).unwrap();
    ws.reload();
    session.drop_files(&ws, SHELL, old, PLAY, &files, |_| {
        panic!("stale owner got a reply")
    });
    release.send(()).unwrap();
    assert!(!rx.recv_timeout(TIMEOUT).unwrap().deliver(&mut ws));
    let rx = drop_to(&mut session, &ws, SHELL, PLAY, &files);
    let next = receive(&mut ws, &rx, SHELL, "accepted");
    assert_ne!(first.get("request"), next.get("request"));
    receive(&mut ws, &rx, SHELL, "running");
    receive(&mut ws, &rx, SHELL, "completed");
}

#[test]
fn failed_capture_does_not_consume_the_ticket_retry_budget() {
    static CAPTURES: AtomicUsize = AtomicUsize::new(0);
    let (dir, mut ws) = open();
    let host = host(&ws, |path| {
        if CAPTURES.fetch_add(1, Ordering::Relaxed) < 1025 {
            return Err(Error::Stale);
        }
        capture(path)
    });
    let mut session = host.session(&mut ws);
    let files = [dir.path().join("private.WAV")];
    for _ in 0..1025 {
        let rx = drop_to(&mut session, &ws, SHELL, PLAY, &files);
        rx.recv_timeout(TIMEOUT).unwrap();
    }
    let rx = drop_to(&mut session, &ws, SHELL, PLAY, &files);
    for state in ["accepted", "running", "completed"] {
        receive(&mut ws, &rx, SHELL, state);
    }
}

#[test]
fn a_foreign_cancel_is_ignored_and_closing_player_stops_its_drop() {
    static GATES: Mutex<Option<Receiver<()>>> = Mutex::new(None);
    let (release, gates) = mpsc::channel();
    *GATES.lock().unwrap() = Some(gates);
    let (dir, mut ws) = open();
    let host = DesktopHost::player(
        &ws,
        "browser",
        |_, _, _| unreachable!(),
        |_, _, stop, started| {
            let gates = GATES.lock().unwrap().take().unwrap();
            gates.recv_timeout(TIMEOUT).unwrap();
            assert!(!stop.load(Ordering::Acquire));
            started();
            gates.recv_timeout(TIMEOUT).unwrap();
            assert!(stop.load(Ordering::Acquire));
            Ok(State::Cancelled)
        },
    )
    .unwrap()
    .with_player_drop(dir.path().join("main.luau"), capture);
    let mut session = host.session(&mut ws);
    let rx = drop_to(&mut session, &ws, SHELL, PLAY, &[dir
        .path()
        .join("private.WAV")]);
    let first = receive(&mut ws, &rx, SHELL, "accepted");
    let op = first.get("op").unwrap().as_str().unwrap();
    let request = first.get("request").unwrap().as_str().unwrap();
    for (from, request, op) in [
        ("browser", request, op),
        (SHELL, request, "other"),
        (SHELL, "other", op),
    ] {
        session.request(
            &ws,
            from,
            DesktopRequest::Cancel {
                generation: ws.desktop_generation(from).unwrap(),
                request: request.into(),
                op: op.into(),
            },
            |_| unreachable!(),
        );
    }
    release.send(()).unwrap();
    receive(&mut ws, &rx, SHELL, "running");
    drop(session);
    release.send(()).unwrap();
    receive(&mut ws, &rx, SHELL, "cancelled");
}
