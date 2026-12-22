//! Exercise the actual Luau reader, dispatch and workspace reload lifecycle.
#![allow(clippy::unwrap_used)]

use {
    moonframe_core::{
        Action, ActionError, ActionPermission, ActionScope, Data, DesktopRequest, DesktopScope,
        MenuEntry, Node, Request, SHELL, SemanticAction, Workspace,
    },
    std::{fs, path::Path},
};

const PLAYER: &str = r#"
local play = ui.declare_action {
    action = "player.play", id = "selection", effects = { "send" },
    available = function(ready) return ready, if ready then "available" else "unavailable" end,
}
local command = {
    id = "audio.play-object", title_key = "player.play", scope = "app",
    accepts = { kind = "audio", representation = "audio/wav" }, effect = "preview",
}
return mod {
    desktop = { commands = { command } },
    menus = { { title = "File", items = { { label = "Play", msg = play.target }, { label = "Close", command = "close-window" } } } },
    keys = { ["secondary-p"] = play.target },
    init = function() return { next = 0 } end,
    update = function(state, msg)
        if play.matches(msg) then
            state.next += 1
            return state, { { to = "app:desktop", msg = {
                method = "choose", request = "r" .. state.next,
                command = command.id, ticket = "1.3.4",
            } } }
        end
    end,
    view = function(_, app)
        return play.button(app.desktop.available and app.desktop.features.playback == true, ui.button "Play")
    end,
}
"#;

fn write(root: &Path, path: &str, src: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, src).unwrap();
}

fn open() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "main.luau", PLAYER);
    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

#[test]
fn menu_key_button_and_authorized_action_queue_one_request_each() {
    let (_dir, mut ws) = open();
    let generation = ws.desktop_generation(SHELL).unwrap();
    let scope = ActionScope {
        namespace: None,
        permission: ActionPermission::Operate,
    };
    let target = SemanticAction {
        action: "player.play".into(),
        id: "selection".into(),
    };
    let revision = ws.view_actions(SHELL, scope).unwrap().revision;
    assert_eq!(
        ws.invoke_action(SHELL, scope, &target, &revision),
        Err(ActionError::Disabled)
    );
    ws.set_desktop(true, &["playback"]);
    assert_eq!(
        ws.invoke_action(SHELL, scope, &target, &revision),
        Err(ActionError::Stale)
    );
    let MenuEntry::Item(item) = &ws.menus()[0].items[0] else {
        unreachable!()
    };
    let menu = item.action.clone();
    ws.dispatch(SHELL, &menu);
    let key = ws.mod_keys().next().unwrap().1.0[0].1.clone();
    ws.dispatch(SHELL, &Action::Send { to: None, msg: key });
    let Node::Button(button) = ws.slot(SHELL).unwrap().view().unwrap() else {
        unreachable!()
    };
    let click = button.action.clone().unwrap();
    ws.dispatch(SHELL, &click);
    let revision = ws.view_actions(SHELL, scope).unwrap().revision;
    ws.invoke_action(SHELL, scope, &target, &revision).unwrap();
    let expected: Vec<_> = (1..=4)
        .map(|id| {
            (
                SHELL.to_string(),
                Request::Desktop(DesktopRequest::Choose {
                    request: format!("r{id}"),
                    ticket: "1.3.4".into(),
                    command: "audio.play-object".into(),
                    generation,
                }),
            )
        })
        .collect();
    assert_eq!(ws.take_requests(), expected);
    let MenuEntry::Item(item) = &ws.menus()[0].items[1] else {
        unreachable!()
    };
    let close = item.action.clone();
    assert!(ws.dispatch(SHELL, &close).is_some());
}

#[test]
fn declarations_change_only_on_successful_root_reload() {
    let (dir, mut ws) = open();
    let generation = ws.desktop_generation(SHELL);
    let command = ws.desktop_commands()[0].clone();
    assert_eq!(command.scope, DesktopScope::App);
    assert_eq!(command.representation, "audio/wav");
    for (before, after) in [
        ("{ command }", "{ command, command }"),
        ("{ command }", "{ command, extra = 3 }"),
        ("audio/wav", "/foo/wav"),
        ("kind =", "handler = 3, kind ="),
        ("scope = \"app\"", "scope = \"remote\""),
        ("effect = \"preview\"", "effect = \"send\""),
        ("title_key =", "unknown ="),
    ] {
        write(dir.path(), "main.luau", &PLAYER.replace(before, after));
        ws.reload();
        assert!(!ws.problems().is_empty(), "{after}");
        assert_eq!(ws.desktop_commands(), std::slice::from_ref(&command));
        assert_eq!(ws.desktop_generation(SHELL), generation);
    }
    write(
        dir.path(),
        "main.luau",
        &PLAYER.replace("audio/wav", "audio/flac"),
    );
    ws.reload();
    assert_eq!(ws.desktop_commands()[0].representation, "audio/flac");
    assert_ne!(ws.desktop_generation(SHELL), generation);
    write(dir.path(), "mods/player/main.luau", PLAYER);
    ws.reload();
    assert!(
        ws.slot("player")
            .unwrap()
            .error()
            .unwrap()
            .to_string()
            .contains("only the shell")
    );
}

#[test]
fn request_rejects_ambient_authority_and_cross_method_fields() {
    let cancel = Data::map([
        ("method", Data::from("cancel")),
        ("request", "r1".into()),
        ("op", "op1".into()),
    ]);
    assert!(matches!(
        Request::parse("desktop", &cancel),
        Ok(Request::Desktop(DesktopRequest::Cancel { .. }))
    ));
    for (key, value) in [
        ("generation", 3.into()),
        ("path", "/a".into()),
        ("ticket", "1".into()),
        ("window", "one".into()),
        ("op", "/x".into()),
        ("request", "".into()),
        ("request", "a".repeat(129).into()),
        ("method", "send".into()),
    ] {
        let Data::Map(mut fields) = cancel.clone() else {
            unreachable!()
        };
        fields.insert(key.into(), value);
        assert!(
            Request::parse("desktop", &Data::Map(fields)).is_err(),
            "{key}"
        );
    }
}

#[test]
fn preview_and_replacement_owners_cannot_receive_another_instances_reply() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "mods/worker/main.luau",
        r#"
        return mod {
            init = function() return { count = 0 } end,
            update = function(state, msg)
                if msg == "go" then return state, { { to = "app:desktop", msg = {
                    method = "cancel", request = "one", op = "op1",
                } } } end
                if msg.desktop then state.count += 1 end
            end,
            view = function() return ui.text "worker" end,
        }
    "#,
    );
    write(
        dir.path(),
        "components/mounter.luau",
        r#"
        return component { example = { label = "x" },
            build = function() return ui.mount { "worker", id = "same" } end }
    "#,
    );
    write(
        dir.path(),
        "main.luau",
        r#"
        return mod {
            init = function() return { shown = true } end,
            update = function(state) state.shown = not state.shown end,
            view = function(state)
                if state.shown then return ui.mount { "worker", id = "same" } end
                return ui.text "hidden"
            end,
        }
    "#,
    );
    let mut ws = Workspace::open(dir.path(), false);
    let owner = "worker#same";
    let preview = "demo:mounter/worker#same";
    assert!(ws.slot(preview).is_some(), "{:?}", ws.problems());
    ws.send(preview, preview, "go".into());
    assert!(ws.take_requests().is_empty());
    ws.send(owner, owner, "go".into());
    ws.send("provider:forged", owner, "go".into());
    assert!(ws.take_requests().is_empty());
    ws.dispatch(owner, &Action::Send {
        to: None,
        msg: "go".into(),
    });
    let requests = ws.take_requests();
    let [(from, Request::Desktop(DesktopRequest::Cancel { generation, .. }))] = &requests[..]
    else {
        unreachable!()
    };
    assert_eq!(from, owner);
    let reply = Data::map([("desktop", Data::map([("request", Data::from("ok"))]))]);
    for key in ["request", "op", "seq", "state", "code"] {
        let partial = Data::map([("desktop", Data::map([(key, Data::from("x"))]))]);
        ws.send("worker", owner, partial.clone());
        ws.send("provider:forged", owner, partial);
    }
    assert_eq!(
        ws.slot(owner).unwrap().state_field("count"),
        Some(Data::Integer(0))
    );
    assert!(!ws.reply_desktop("worker", *generation, reply.clone()));
    assert!(ws.reply_desktop(owner, *generation, reply.clone()));
    assert_eq!(
        ws.slot(owner).unwrap().state_field("count"),
        Some(Data::Integer(1))
    );
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    assert!(ws.bind_desktop_preview(owner, *generation, &stop));
    ws.send(SHELL, SHELL, "toggle".into());
    assert!(stop.load(std::sync::atomic::Ordering::Acquire));
    assert!(!ws.reply_desktop(owner, *generation, reply.clone()));
    ws.send(SHELL, SHELL, "toggle".into());
    assert!(!ws.reply_desktop(owner, *generation, reply));
    assert_eq!(
        ws.slot(owner).unwrap().state_field("count"),
        Some(Data::Integer(0))
    );
    let choice = Data::map([("desktop", Data::map([("id", Data::from("choice"))]))]);
    ws.dispatch(owner, &Action::Send {
        to: None,
        msg: choice,
    });
    assert_eq!(
        ws.slot(owner).unwrap().state_field("count"),
        Some(Data::Integer(1))
    );
}

#[test]
fn component_declarations_and_transport_requests_are_validated_and_protected() {
    let dir = tempfile::tempdir().unwrap();
    let src = r#"
        return mod {
            desktop = {
                commands = {
                    {
                        id = "audio.play-object", title_key = "player.play", scope = "app",
                        accepts = { kind = "audio", representation = "audio/wav" }, effect = "preview",
                    },
                },
                components = {
                    {
                        id = "player.transport",
                        version = 1,
                        title_key = "player.transport",
                        size = { min_width = 280, min_height = 120, default_width = 360, default_height = 160, max_width = 640, max_height = 320 },
                        state_schema = { name = "player.transport", version = 1, fields = { "state", "position", "duration", "sample_rate", "op", "seq" } },
                        commands = { "pause", "resume", "seek", "stop" },
                    },
                },
            },
            init = function() return { forged = 0 } end,
            update = function(state, msg)
                if type(msg) == "table" and msg.desktop and msg.desktop.transport then
                    state.forged += 1
                elseif msg == "control" then
                    return state, { { to = "app:desktop", msg = { method = "control", mount = "m1", command = "seek", frame = 48000 } } }
                elseif msg == "hide" then
                    return state, { { to = "app:desktop", msg = { method = "visibility", mount = "m1", visible = false } } }
                end
            end,
            view = function() return ui.text "player" end,
        }
    "#;
    write(dir.path(), "main.luau", src);
    let mut ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(ws.desktop_components().len(), 1);
    assert_eq!(ws.desktop_components()[0].id, "player.transport");
    assert_eq!(ws.desktop_components()[0].version, 1);

    // Malformed reload preserves previous valid component descriptor.
    write(
        dir.path(),
        "main.luau",
        &src.replace("default_width = 360", "default_width = 100"),
    );
    ws.reload();
    assert!(!ws.problems().is_empty());
    assert_eq!(ws.desktop_components().len(), 1);
    assert_eq!(ws.desktop_components()[0].size.default_width, 360);

    // Forged transport reply from a mod or provider is dropped.
    let forged = Data::map([("desktop", Data::map([("transport", Data::from("fake"))]))]);
    ws.send(SHELL, SHELL, forged.clone());
    ws.send("provider:fake", SHELL, forged);
    assert_eq!(
        ws.slot(SHELL).unwrap().state_field("forged"),
        Some(Data::Integer(0))
    );

    // Control requires a real user gesture; visibility does not.
    ws.send(SHELL, SHELL, "control".into());
    assert!(ws.take_requests().is_empty());
    ws.dispatch(SHELL, &Action::Send {
        to: None,
        msg: "control".into(),
    });
    assert!(matches!(
        &ws.take_requests()[..],
        [(owner, Request::Desktop(DesktopRequest::Control { mount, command, frame: Some(48000), .. }))]
        if owner == SHELL && mount == "m1" && command == "seek"
    ));
    ws.send(SHELL, SHELL, "hide".into());
    assert!(matches!(
        &ws.take_requests()[..],
        [(owner, Request::Desktop(DesktopRequest::Visibility { mount, visible: false, .. }))]
        if owner == SHELL && mount == "m1"
    ));

    // Reject cross-method / invalid control fields.
    assert!(
        Request::parse(
            "desktop",
            &Data::map([
                ("method", "control".into()),
                ("mount", "m1".into()),
                ("command", "pause".into()),
                ("frame", Data::Integer(10)),
            ])
        )
        .is_err()
    );
    assert!(
        Request::parse(
            "desktop",
            &Data::map([
                ("method", "control".into()),
                ("mount", "m1".into()),
                ("command", "seek".into()),
                ("frame", Data::Integer(-1)),
            ])
        )
        .is_err()
    );
    assert!(
        Request::parse(
            "desktop",
            &Data::map([
                ("method", "control".into()),
                ("mount", "m1".into()),
                ("command", "record".into()),
            ])
        )
        .is_err()
    );
}
