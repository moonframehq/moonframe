//! Exercise the worker adapter through real Luau origin binding and reply delivery.
//! The byte source and player are synthetic. No platform audio device is touched.
#![cfg(feature = "desktop")]
#![allow(clippy::unwrap_used)]

use {
    moonframe_core::{Action, Data, DesktopRequest, Request, SHELL, Workspace},
    moonframe_desktop::{Error, State},
    moonframe_providers::desktop::{DesktopHost, DesktopSession, Reply, Selection},
    std::{
        fs,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
            mpsc::{self, Receiver},
        },
        time::Duration,
    },
};

const TIMEOUT: Duration = Duration::from_secs(10);
const OTHER: &str = "other#peer";
const PLAYER: &str = r#"
return mod {
    desktop = { commands = { {
        id = "audio.play-object", title_key = "player.play", scope = "app",
        accepts = { kind = "audio", representation = "audio/wav" }, effect = "preview",
    } } },
    init = function() return { count = 0 } end,
    update = function(state, msg)
        if msg == "choose" then
            return state, { { to = "app:desktop", msg = {
                method = "choose", request = "r1", command = "audio.play-object", ticket = "42.1.row",
            } } }
        elseif msg.desktop then
            state.count += 1
            state.reply = msg.desktop
        end
    end,
    view = function() return ui.mount { "other", id = "peer" } end,
}
"#;
const CHILD: &str = r#"
return mod {
    init = function() return { count = 0 } end,
    update = function(state, msg)
        if msg.desktop then
            state.count += 1
            state.reply = msg.desktop
        end
    end,
    view = function() return ui.text "Other" end,
}
"#;

fn open() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("mods/other")).unwrap();
    fs::write(dir.path().join("main.luau"), PLAYER).unwrap();
    fs::write(dir.path().join("mods/other/main.luau"), CHILD).unwrap();
    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(ws.desktop_generation(OTHER).is_some());
    (dir, ws)
}

fn capture(_: &Workspace, owner: &str, ticket: &str) -> Result<Selection, Error> {
    assert_eq!(owner, SHELL);
    if ticket != "42.1.row" {
        return Err(Error::Stale);
    }
    Ok(Selection {
        revision: 42,
        read: Box::new(|_| Ok(vec![2, 3, 5, 7])),
    })
}

fn choose(ws: &mut Workspace) -> DesktopRequest {
    ws.dispatch(SHELL, &Action::Send {
        to: None,
        msg: "choose".into(),
    });
    let requests = ws.take_requests();
    let [(from, Request::Desktop(request))] = &requests[..] else {
        unreachable!()
    };
    assert_eq!(from, SHELL);
    request.clone()
}

fn dispatch(
    session: &mut DesktopSession,
    ws: &Workspace,
    from: &str,
    request: DesktopRequest,
) -> Receiver<Reply> {
    let (tx, rx) = mpsc::channel();
    session.request(ws, from, request, move |reply| {
        let _ = tx.send(reply);
    });
    rx
}

fn deliver(rx: &Receiver<Reply>, ws: &mut Workspace, owner: &str, state: &str) -> Data {
    assert!(rx.recv_timeout(TIMEOUT).unwrap().deliver(ws));
    let reply = ws.slot(owner).unwrap().state_field("reply").unwrap();
    assert_eq!(reply.get("state").and_then(Data::as_str), Some(state));
    assert_eq!(reply.get("request").and_then(Data::as_str), Some("r1"));
    reply
}

#[test]
fn owner_only_delivery_and_duplicate_choose_replays_outcome_without_restart() {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    let (_dir, mut ws) = open();
    let host = DesktopHost::player(&ws, SHELL, capture, |bytes, op, _, started| {
        assert_eq!(bytes, [2, 3, 5, 7]);
        assert!(!op.is_empty());
        STARTS.fetch_add(1, Ordering::Relaxed);
        started();
        Ok(State::Completed)
    })
    .unwrap();
    let mut session = host.session(&mut ws);
    let call = choose(&mut ws);
    let rx = dispatch(&mut session, &ws, SHELL, call.clone());
    let accepted = deliver(&rx, &mut ws, SHELL, "accepted");
    let running = deliver(&rx, &mut ws, SHELL, "running");
    let completed = deliver(&rx, &mut ws, SHELL, "completed");
    for (seq, reply) in [("1", &accepted), ("2", &running), ("3", &completed)] {
        assert_eq!(reply.get("seq").and_then(Data::as_str), Some(seq));
        assert_eq!(reply.get("op"), accepted.get("op"));
    }
    let retry = dispatch(&mut session, &ws, SHELL, call.clone());
    assert_eq!(deliver(&retry, &mut ws, SHELL, "completed"), completed);
    assert_eq!(STARTS.load(Ordering::Relaxed), 1);
    let mut changed = call;
    let DesktopRequest::Choose { ticket, .. } = &mut changed else {
        unreachable!()
    };
    *ticket = "42.2.other".into();
    let conflict = dispatch(&mut session, &ws, SHELL, changed);
    let reply = deliver(&conflict, &mut ws, SHELL, "failed");
    assert_eq!(reply.get("code").and_then(Data::as_str), Some("conflict"));
    assert_eq!(
        ws.slot(OTHER).unwrap().state_field("count"),
        Some(Data::Integer(0))
    );
}

#[test]
fn foreign_owner_is_denied_and_cannot_cancel_a_running_preview() {
    // The test explicitly releases the fake backend after each cancellation
    // attempt. No race between the worker checking its flag and the next call.
    static GATE: Mutex<Option<Receiver<mpsc::Sender<bool>>>> = Mutex::new(None);
    let (tx, rx) = mpsc::channel();
    *GATE.lock().unwrap() = Some(rx);
    let (_dir, mut ws) = open();
    let host = DesktopHost::player(&ws, SHELL, capture, |_, _, stop, started| {
        let gate = GATE.lock().unwrap().take().unwrap();
        started();
        loop {
            let check = gate.recv_timeout(TIMEOUT).unwrap();
            let cancelled = stop.load(Ordering::Acquire);
            check.send(cancelled).unwrap();
            if cancelled {
                break;
            }
        }
        Ok(State::Cancelled)
    })
    .unwrap();
    let mut session = host.session(&mut ws);
    let call = choose(&mut ws);
    let mut foreign = call.clone();
    let DesktopRequest::Choose { generation, .. } = &mut foreign else {
        unreachable!()
    };
    *generation = ws.desktop_generation(OTHER).unwrap();
    let denied = dispatch(&mut session, &ws, OTHER, foreign);
    let reply = deliver(&denied, &mut ws, OTHER, "failed");
    assert_eq!(reply.get("code").and_then(Data::as_str), Some("denied"));
    assert_eq!(
        ws.slot(SHELL).unwrap().state_field("count"),
        Some(Data::Integer(0))
    );
    let rx = dispatch(&mut session, &ws, SHELL, call);
    let accepted = deliver(&rx, &mut ws, SHELL, "accepted");
    let op = accepted.get("op").and_then(Data::as_str).unwrap();
    deliver(&rx, &mut ws, SHELL, "running");
    let (_other_dir, mut second) = open();
    let mut second_session = host.session(&mut second);
    let second_call = choose(&mut second);
    let busy = dispatch(&mut second_session, &second, SHELL, second_call);
    let reply = deliver(&busy, &mut second, SHELL, "failed");
    assert_eq!(reply.get("code").and_then(Data::as_str), Some("busy"));
    assert_ne!(reply.get("op"), accepted.get("op"));

    for (owner, alias) in [(OTHER, op), (SHELL, "wrong"), (SHELL, op)] {
        let request = DesktopRequest::Cancel {
            request: "r1".into(),
            op: alias.into(),
            generation: ws.desktop_generation(owner).unwrap(),
        };
        dispatch(&mut session, &ws, owner, request);
        let (check, observed) = mpsc::channel();
        tx.send(check).unwrap();
        assert_eq!(
            observed.recv_timeout(TIMEOUT).unwrap(),
            owner == SHELL && alias == op
        );
    }
    deliver(&rx, &mut ws, SHELL, "cancelled");
}

#[test]
fn reload_invalidates_enqueued_requests_and_pending_replies() {
    let (dir, mut ws) = open();
    let host = DesktopHost::player(&ws, SHELL, capture, |_, _, _, started| {
        started();
        Ok(State::Completed)
    })
    .unwrap();
    let mut session = host.session(&mut ws);
    let old_generation = ws.desktop_generation(SHELL);
    let old = choose(&mut ws);
    let rx = dispatch(&mut session, &ws, SHELL, old.clone());
    let pending: Vec<_> = (0..3).map(|_| rx.recv_timeout(TIMEOUT).unwrap()).collect();
    let (_other_dir, mut second) = open();
    assert!(!pending[0].clone().deliver(&mut second));
    fs::write(
        dir.path().join("main.luau"),
        format!("{PLAYER}\n-- new owner"),
    )
    .unwrap();
    ws.reload();
    assert_ne!(ws.desktop_generation(SHELL), old_generation);
    for reply in pending {
        assert!(!reply.deliver(&mut ws));
    }
    let stale = dispatch(&mut session, &ws, SHELL, old);
    assert!(matches!(
        stale.recv_timeout(TIMEOUT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    let fresh = choose(&mut ws);
    let rx = dispatch(&mut session, &ws, SHELL, fresh);
    deliver(&rx, &mut ws, SHELL, "accepted");
    deliver(&rx, &mut ws, SHELL, "running");
    deliver(&rx, &mut ws, SHELL, "completed");
}

#[test]
fn replacing_the_owner_stops_the_old_job_without_transferring_control() {
    static GATE: Mutex<Option<Receiver<mpsc::Sender<bool>>>> = Mutex::new(None);
    let (tx, gate) = mpsc::channel();
    *GATE.lock().unwrap() = Some(gate);
    let (dir, mut ws) = open();
    let host = DesktopHost::player(&ws, SHELL, capture, |_, _, stop, started| {
        started();
        let Some(gate) = GATE.lock().unwrap().take() else {
            return Ok(State::Completed);
        };
        for _ in 0..3 {
            let check = gate.recv_timeout(TIMEOUT).unwrap();
            check.send(stop.load(Ordering::Acquire)).unwrap();
        }
        Ok(State::Cancelled)
    })
    .unwrap();
    let mut session = host.session(&mut ws);
    let call = choose(&mut ws);
    let rx = dispatch(&mut session, &ws, SHELL, call);
    deliver(&rx, &mut ws, SHELL, "accepted");
    deliver(&rx, &mut ws, SHELL, "running");

    let stopped = || {
        let (check, observed) = mpsc::channel();
        tx.send(check).unwrap();
        observed.recv_timeout(TIMEOUT).unwrap()
    };
    let source = dir.path().join("main.luau");
    let before = ws.desktop_generation(SHELL);
    fs::write(&source, "broken syntax!").unwrap();
    ws.reload();
    assert_eq!(before, ws.desktop_generation(SHELL));
    assert!(!stopped());
    let bad_view = PLAYER.replace(
        r#"ui.mount { "other", id = "peer" }"#,
        r#"error("bad first view")"#,
    );
    fs::write(&source, bad_view).unwrap();
    ws.reload();
    assert!(!ws.problems().is_empty());
    assert_eq!(before, ws.desktop_generation(SHELL));
    assert!(!stopped());
    // Replaying the original request must still reach the running job.
    let retry = choose(&mut ws);
    let pending = dispatch(&mut session, &ws, SHELL, retry);
    deliver(&pending, &mut ws, SHELL, "running");
    fs::write(source, format!("{PLAYER}\n-- replaced")).unwrap();
    ws.reload();
    assert_ne!(before, ws.desktop_generation(SHELL));
    assert!(stopped());
    assert!(!rx.recv_timeout(TIMEOUT).unwrap().deliver(&mut ws));

    // The new owner can use its own first request after the lease is released.
    let fresh = choose(&mut ws);
    let rx = dispatch(&mut session, &ws, SHELL, fresh);
    deliver(&rx, &mut ws, SHELL, "accepted");
    deliver(&rx, &mut ws, SHELL, "running");
    deliver(&rx, &mut ws, SHELL, "completed");
}

#[test]
fn closing_the_source_window_does_not_stop_running_playback() {
    static GATE: Mutex<Option<Receiver<mpsc::Sender<bool>>>> = Mutex::new(None);
    let (tx, gate) = mpsc::channel();
    *GATE.lock().unwrap() = Some(gate);
    let (_dir, mut ws) = open();
    let host = DesktopHost::player(&ws, SHELL, capture, |_, _, stop, started| {
        started();
        let gate = GATE.lock().unwrap().take().unwrap();
        let check = gate.recv_timeout(TIMEOUT).unwrap();
        check.send(stop.load(Ordering::Acquire)).unwrap();
        Ok(State::Completed)
    })
    .unwrap();
    let mut session = host.session(&mut ws);
    let call = choose(&mut ws);
    let rx = dispatch(&mut session, &ws, SHELL, call);
    deliver(&rx, &mut ws, SHELL, "accepted");
    deliver(&rx, &mut ws, SHELL, "running");
    drop(ws);
    drop(session);
    let (check, observed) = mpsc::channel();
    tx.send(check).unwrap();
    assert!(!observed.recv_timeout(TIMEOUT).unwrap());
    rx.recv_timeout(TIMEOUT).unwrap();
}

#[test]
fn scoped_owner_reload_stops_only_its_own_preview() {
    use {
        moonframe_core::ShellReload,
        std::sync::{Arc, atomic::AtomicBool},
    };

    let (dir, mut ws) = open();
    let running = Arc::new(AtomicBool::new(false));
    let generation = ws.desktop_generation(OTHER).unwrap();
    assert!(ws.bind_desktop_preview(OTHER, generation, &running));
    let changed = dir.path().join("mods/other/main.luau");
    fs::write(&changed, CHILD.replace("Other", "Changed")).unwrap();
    let edit = ws.shell_loader().prepare_edit(&changed).unwrap();
    assert_eq!(ws.apply_module_reload(edit), ShellReload::Applied);
    assert!(running.load(Ordering::Acquire));
    assert!(!ws.bind_desktop_preview(OTHER, generation, &running));
}

#[test]
fn reload_while_reading_never_starts_the_old_selection() {
    static READ: Mutex<Option<(mpsc::Sender<()>, Receiver<()>)>> = Mutex::new(None);
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    let (entered, reading) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    *READ.lock().unwrap() = Some((entered, resume));
    let (dir, mut ws) = open();
    let host = DesktopHost::player(
        &ws,
        SHELL,
        |ws, owner, ticket| {
            let mut selection = capture(ws, owner, ticket)?;
            if let Some((entered, resume)) = READ.lock().unwrap().take() {
                // Simulate an in-flight read which cannot itself be cancelled.
                selection.read = Box::new(move |_| {
                    entered.send(()).unwrap();
                    resume.recv_timeout(TIMEOUT).unwrap();
                    Ok(vec![1, 2, 3])
                });
            }
            Ok(selection)
        },
        |_, _, _, started| {
            STARTS.fetch_add(1, Ordering::Relaxed);
            started();
            Ok(State::Completed)
        },
    )
    .unwrap();
    let mut session = host.session(&mut ws);
    let old = choose(&mut ws);
    let rx = dispatch(&mut session, &ws, SHELL, old);
    deliver(&rx, &mut ws, SHELL, "accepted");
    reading.recv_timeout(TIMEOUT).unwrap();
    fs::write(dir.path().join("main.luau"), format!("{PLAYER}\n-- reload")).unwrap();
    ws.reload();
    release.send(()).unwrap();
    assert!(!rx.recv_timeout(TIMEOUT).unwrap().deliver(&mut ws));
    assert_eq!(STARTS.load(Ordering::Relaxed), 0);

    let fresh = choose(&mut ws);
    let rx = dispatch(&mut session, &ws, SHELL, fresh);
    deliver(&rx, &mut ws, SHELL, "accepted");
    deliver(&rx, &mut ws, SHELL, "running");
    deliver(&rx, &mut ws, SHELL, "completed");
    assert_eq!(STARTS.load(Ordering::Relaxed), 1);
}

#[test]
fn transport_descriptor_requires_exact_supported_commands() {
    use std::sync::atomic::AtomicBool;

    static CONTROLLED_RUNS: AtomicUsize = AtomicUsize::new(0);
    static FALLBACK_RUNS: AtomicUsize = AtomicUsize::new(0);

    fn player_with_commands(commands_luau: &str) -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let src = format!(
            r#"
return mod {{
    desktop = {{
        commands = {{ {{
            id = "audio.play-object", title_key = "player.play", scope = "app",
            accepts = {{ kind = "audio", representation = "audio/wav" }}, effect = "preview",
        }} }},
        components = {{ {{
            id = "player.transport",
            version = 1,
            title_key = "player.transport",
            size = {{ min_width = 280, min_height = 160, default_width = 360, default_height = 180 }},
            state_schema = {{
                name = "player.transport",
                version = 1,
                fields = {{ "state", "position", "duration", "sample_rate", "op", "seq" }},
            }},
            commands = {commands_luau},
        }} }},
    }},
    subscribe = {{ "provider/desktop" }},
    init = function() return {{ drop_playback = false, transport = false }} end,
    update = function(state, msg)
        if type(msg) == "table" and msg.topic == "provider/desktop" then
            local flags = msg.value
            state.drop_playback = flags ~= nil and flags.available == true and flags.features.drop_playback == true
            state.transport = flags ~= nil and flags.available == true and flags.features.transport == true
        elseif msg == "choose" then
            return state, {{ {{ to = "app:desktop", msg = {{
                method = "choose", request = "r1", command = "audio.play-object", ticket = "42.1.row",
            }} }} }}
        elseif type(msg) == "table" and msg.desktop then
            state.reply = msg.desktop
        end
    end,
    view = function() return ui.text "player" end,
}}
"#
        );
        fs::write(dir.path().join("main.luau"), src).unwrap();
        let ws = Workspace::open(dir.path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        (dir, ws)
    }

    fn client_ws() -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let src = r#"
return mod {
    subscribe = { "provider/desktop" },
    init = function() return { playback = false, transport = false } end,
    update = function(state, msg)
        if type(msg) == "table" and msg.topic == "provider/desktop" then
            local flags = msg.value
            state.playback = flags ~= nil and flags.available == true and flags.features.playback == true
            state.transport = flags ~= nil and flags.available == true and flags.features.transport == true
        elseif msg == "choose" then
            return state, { { to = "app:desktop", msg = {
                method = "choose", request = "r1", command = "audio.play-object", ticket = "42.1.row",
            } } }
        elseif type(msg) == "table" and msg.desktop and msg.desktop.request then
            state.reply = msg.desktop
        end
    end,
    view = function() return ui.text "client" end,
}
"#;
        fs::write(dir.path().join("main.luau"), src).unwrap();
        let ws = Workspace::open(dir.path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        (dir, ws)
    }

    struct NoopControl;
    impl moonframe_providers::desktop::PlaybackControl for NoopControl {
        fn pause(&self) -> Result<(), Error> {
            Ok(())
        }

        fn resume(&self) -> Result<(), Error> {
            Ok(())
        }

        fn seek(&self, _: u64) -> Result<(), Error> {
            Ok(())
        }

        fn cancel(&self) {}
    }

    fn controlled_stub(
        _: &[u8],
        _: &str,
        _: &AtomicBool,
        on_start: &dyn Fn(std::sync::Arc<dyn moonframe_providers::desktop::PlaybackControl>),
        _: &dyn Fn(moonframe_providers::desktop::PlaybackStatus),
    ) -> Result<State, Error> {
        CONTROLLED_RUNS.fetch_add(1, Ordering::Relaxed);
        on_start(std::sync::Arc::new(NoopControl));
        Ok(State::Completed)
    }

    fn fallback_stub(
        _: &[u8],
        _: &str,
        _: &AtomicBool,
        started: &dyn Fn(),
    ) -> Result<State, Error> {
        FALLBACK_RUNS.fetch_add(1, Ordering::Relaxed);
        started();
        Ok(State::Completed)
    }

    // Subsets or empty command declarations must NOT enable transport controls.
    for commands in ["{}", r#"{ "pause" }"#, r#"{ "pause", "resume", "seek" }"#] {
        let before_ctrl = CONTROLLED_RUNS.load(Ordering::Relaxed);
        let before_fallback = FALLBACK_RUNS.load(Ordering::Relaxed);
        let (player_dir, mut player_ws) = player_with_commands(commands);
        let (_client_dir, mut client) = client_ws();
        let player_main = player_dir.path().join("main.luau");
        let host = DesktopHost::player(&player_ws, SHELL, capture, fallback_stub)
            .unwrap()
            .with_player_drop(player_main, |_| unreachable!("no drop"))
            .with_controlled_play(controlled_stub);

        let _player_session = host.session(&mut player_ws);
        assert_eq!(
            player_ws.slot(SHELL).unwrap().state_field("drop_playback"),
            Some(Data::Bool(true)),
        );
        assert_eq!(
            player_ws.slot(SHELL).unwrap().state_field("transport"),
            Some(Data::Bool(false)),
            "player window must not advertise transport for {commands}"
        );

        let mut client_session = host.session(&mut client);
        assert_eq!(
            client.slot(SHELL).unwrap().state_field("playback"),
            Some(Data::Bool(true)),
        );
        assert_eq!(
            client.slot(SHELL).unwrap().state_field("transport"),
            Some(Data::Bool(false)),
            "client window must not advertise transport for {commands}"
        );

        let call = choose(&mut client);
        let rx = dispatch(&mut client_session, &client, SHELL, call);
        deliver(&rx, &mut client, SHELL, "accepted");
        deliver(&rx, &mut client, SHELL, "running");
        deliver(&rx, &mut client, SHELL, "completed");
        assert_eq!(CONTROLLED_RUNS.load(Ordering::Relaxed), before_ctrl);
        assert_eq!(FALLBACK_RUNS.load(Ordering::Relaxed), before_fallback + 1);
    }

    // Exact supported command set (canonical or reordered) enables transport.
    for commands in [
        r#"{ "pause", "resume", "seek", "stop" }"#,
        r#"{ "stop", "seek", "resume", "pause" }"#,
    ] {
        let before_ctrl = CONTROLLED_RUNS.load(Ordering::Relaxed);
        let before_fallback = FALLBACK_RUNS.load(Ordering::Relaxed);
        let (player_dir, mut player_ws) = player_with_commands(commands);
        let (_client_dir, mut client) = client_ws();
        let player_main = player_dir.path().join("main.luau");
        let host = DesktopHost::player(&player_ws, SHELL, capture, fallback_stub)
            .unwrap()
            .with_player_drop(player_main, |_| unreachable!("no drop"))
            .with_controlled_play(controlled_stub);

        let _player_session = host.session(&mut player_ws);
        assert_eq!(
            player_ws.slot(SHELL).unwrap().state_field("drop_playback"),
            Some(Data::Bool(true)),
        );
        assert_eq!(
            player_ws.slot(SHELL).unwrap().state_field("transport"),
            Some(Data::Bool(true)),
            "player window should advertise transport for {commands}"
        );

        let mut client_session = host.session(&mut client);
        assert_eq!(
            client.slot(SHELL).unwrap().state_field("playback"),
            Some(Data::Bool(true)),
        );
        assert_eq!(
            client.slot(SHELL).unwrap().state_field("transport"),
            Some(Data::Bool(true)),
            "client window should advertise transport for {commands}"
        );

        let call = choose(&mut client);
        let rx = dispatch(&mut client_session, &client, SHELL, call);
        loop {
            assert!(rx.recv_timeout(TIMEOUT).unwrap().deliver(&mut client));
            if let Some(reply) = client.slot(SHELL).unwrap().state_field("reply")
                && reply.get("state").and_then(Data::as_str) == Some("completed")
            {
                break;
            }
        }
        assert_eq!(CONTROLLED_RUNS.load(Ordering::Relaxed), before_ctrl + 1);
        assert_eq!(FALLBACK_RUNS.load(Ordering::Relaxed), before_fallback);
    }
}
