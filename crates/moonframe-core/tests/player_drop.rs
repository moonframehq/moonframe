//! Player owns only the native command target and its private status. A
//! drag must never turn into a filename, ticket or playback request in Luau.
#![allow(clippy::unwrap_used)]

use {
    moonframe_core::{
        Action, Data, DesktopRequest, Node, Pressed, Request, SHELL, TextOf, Workspace,
    },
    std::{fs, path::Path},
};

const COMMAND: &str = "audio.play-object";

fn open() -> Workspace {
    let ws = Workspace::open(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/player"),
        false,
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws
}

fn drawn(ws: &Workspace) -> String {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.drawn_text(&TextOf::Mod(SHELL.into())).unwrap()
}

fn targets(node: &Node) -> usize {
    let Node::Stack(stack) = node else {
        return 0;
    };
    let mut count = 0;
    if let Some(pointer) = &stack.pointer
        && let Some(drop) = &pointer.drop
    {
        assert!(stack.frame.grow);
        assert!(pointer.to.is_none());
        assert_eq!(drop, &Data::map([("desktop_command", COMMAND.into())]));
        count += 1;
    }
    count + stack.children.iter().map(targets).sum::<usize>()
}

fn stop(node: &Node) -> Option<&Action> {
    match node {
        Node::Stack(stack) => stack.children.iter().find_map(stop),
        Node::Button(button) if button.label == "Stop" && !button.disabled => {
            button.action.as_ref()
        },
        _ => None,
    }
}

fn view(ws: &Workspace) -> &Node {
    ws.slot(SHELL).unwrap().view().unwrap()
}

fn progress(request: &str, op: &str, seq: &str, state: &str, code: Option<&str>) -> Data {
    let payload = Data::map([
        ("request", request.into()),
        ("op", op.into()),
        ("seq", seq.into()),
        ("state", state.into()),
        ("code", code.map_or(Data::Nil, Data::from)),
    ]);
    Data::map([("desktop", payload)])
}

fn reply(ws: &mut Workspace, msg: Data) {
    let generation = ws.desktop_generation(SHELL).unwrap();
    assert!(ws.reply_desktop(SHELL, generation, msg));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn state(ws: &Workspace) -> Data {
    ws.slot(SHELL).unwrap().state_field("playing").unwrap()
}

#[test]
fn native_drop_requires_the_specific_feature_and_private_sender() {
    let mut ws = open();
    let [command] = ws.desktop_commands() else {
        unreachable!()
    };
    assert_eq!(command.id, COMMAND);
    for (available, features) in [
        (false, &[][..]),
        (true, &["playback"][..]),
        (false, &["drop_playback"][..]),
    ] {
        ws.set_desktop(available, features);
        assert_eq!(targets(view(&ws)), 0);
        assert!(drawn(&ws).contains("Play with Player"));
        reply(&mut ws, progress("one", "preview", "1", "accepted", None));
        assert_eq!(state(&ws), Data::Nil);
    }
    ws.set_desktop(true, &["drop_playback"]);
    assert_eq!(targets(view(&ws)), 1);
    assert!(drawn(&ws).contains("Drop a WAV file here"));
    ws.send(
        "provider:fake",
        SHELL,
        progress("x", "fake", "1", "accepted", None),
    );
    ws.send(
        "provider:fake",
        SHELL,
        Data::map([
            ("desktop_command", COMMAND.into()),
            ("paths", Data::List(vec!["private.wav".into()])),
        ]),
    );
    assert_eq!(state(&ws), Data::Nil);
    assert!(stop(view(&ws)).is_none());
    assert!(ws.take_requests().is_empty());
}

#[test]
fn rejected_drop_cannot_steal_stop_while_loading_or_playing() {
    for running in [false, true] {
        let mut ws = open();
        ws.set_desktop(true, &["drop_playback"]);
        let generation = ws.desktop_generation(SHELL).unwrap();
        reply(&mut ws, progress("one", "original", "1", "accepted", None));
        assert!(drawn(&ws).contains("Loading audio"));
        if running {
            reply(&mut ws, progress("one", "original", "2", "running", None));
            assert!(drawn(&ws).contains("Playing"));
        }
        let current = state(&ws);
        reply(
            &mut ws,
            progress("two", "rejected", "1", "failed", Some("busy")),
        );
        assert!(drawn(&ws).contains("Stop playback before dropping another file"));
        assert_eq!(state(&ws), current);
        assert_eq!(targets(view(&ws)), 1);
        let action = stop(view(&ws)).unwrap().clone();
        ws.dispatch(SHELL, &action);
        ws.dispatch(SHELL, &action);
        assert!(drawn(&ws).contains("Stopping"));
        assert!(stop(view(&ws)).is_none());
        assert_eq!(ws.take_requests(), vec![(
            SHELL.to_owned(),
            Request::Desktop(DesktopRequest::Cancel {
                generation,
                request: "one".into(),
                op: "original".into(),
            })
        )]);
        reply(&mut ws, progress("one", "original", "3", "cancelled", None));
        assert!(drawn(&ws).contains("Stopped"));
        assert!(stop(view(&ws)).is_none());
        assert_eq!(targets(view(&ws)), 1);
    }
}

#[test]
fn stale_replies_do_not_reopen_controls_or_replace_a_newer_drop() {
    let mut ws = open();
    ws.set_desktop(true, &["drop_playback"]);
    reply(
        &mut ws,
        progress("wrong", "a", "1", "failed", Some("unsupported")),
    );
    assert!(drawn(&ws).contains("Drop one WAV file"));
    reply(&mut ws, progress("first", "b", "1", "accepted", None));
    reply(&mut ws, progress("first", "b", "2", "running", None));
    let running = state(&ws);
    let old_stop = stop(view(&ws)).unwrap().clone();
    for stale in [
        progress("first", "b", "1", "accepted", None),
        progress("first", "wrong", "3", "failed", Some("stale")),
        progress("wrong", "a", "3", "completed", None),
    ] {
        reply(&mut ws, stale);
        assert_eq!(state(&ws), running);
    }
    reply(&mut ws, progress("first", "b", "3", "completed", None));
    reply(&mut ws, progress("first", "b", "2", "running", None));
    assert!(drawn(&ws).contains("Playback finished"));
    assert!(stop(view(&ws)).is_none());
    reply(&mut ws, progress("next", "c", "1", "accepted", None));
    reply(&mut ws, progress("first", "b", "1", "accepted", None));
    reply(
        &mut ws,
        progress("first", "b", "3", "failed", Some("device_failed")),
    );
    assert_eq!(state(&ws).get("op").and_then(Data::as_str), Some("c"));
    ws.dispatch(SHELL, &old_stop);
    assert!(ws.take_requests().is_empty());
    assert!(stop(view(&ws)).is_some());
    reply(&mut ws, progress("next", "c", "3", "unknown", None));
    assert!(drawn(&ws).contains("Player disconnected"));
    assert!(stop(view(&ws)).is_none());
    assert!(ws.take_requests().is_empty());
}

#[test]
fn escape_and_stop_share_one_cancel_action() {
    let mut ws = open();
    ws.set_desktop(true, &["drop_playback"]);
    reply(&mut ws, progress("load", "audio", "1", "accepted", None));
    let key = Pressed {
        key: "escape",
        text: None,
        ctrl: false,
        alt: false,
        shift: false,
        cmd: false,
    };
    let (owner, keys) = ws.mod_keys().next().unwrap();
    assert_eq!(owner, SHELL);
    let escape = keys
        .message(None, &key, cfg!(target_os = "macos"), false)
        .unwrap()
        .clone();
    let Some(Action::Send { msg, .. }) = stop(view(&ws)) else {
        unreachable!()
    };
    assert_eq!(msg.get("action"), escape.get("action"));
    assert_eq!(msg.get("id").and_then(Data::as_str), Some("load"));
    ws.dispatch(SHELL, &Action::Send {
        to: None,
        msg: escape,
    });
    assert!(
        matches!(&ws.take_requests()[..], [(owner, Request::Desktop(DesktopRequest::Cancel {request, op, ..}))]
        if owner == SHELL && request == "load" && op == "audio")
    );
    assert!(drawn(&ws).contains("Stopping"));
}

#[test]
fn reloading_resets_controls_and_disabling_the_host_clears_them() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("main.luau");
    let src = include_str!("../../../examples/player/main.luau");
    fs::write(&file, src).unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    ws.set_desktop(true, &["drop_playback"]);
    let previous = ws.desktop_generation(SHELL).unwrap();
    reply(&mut ws, progress("old", "a", "1", "accepted", None));
    fs::write(file, format!("{src}\n-- reload")).unwrap();
    ws.reload();
    assert_ne!(ws.desktop_generation(SHELL), Some(previous));
    assert!(!ws.reply_desktop(SHELL, previous, progress("old", "a", "2", "running", None)));
    assert_eq!(state(&ws), Data::Nil);
    assert_eq!(targets(view(&ws)), 1);
    reply(&mut ws, progress("new", "b", "1", "accepted", None));
    assert!(stop(view(&ws)).is_some());
    ws.set_desktop(false, &[]);
    assert_eq!(state(&ws), Data::Nil);
    assert_eq!(targets(view(&ws)), 0);
    assert!(stop(view(&ws)).is_none());
}
