//! Simple's activity bar (`apps/simple/components/simple-apps`, `app-rail`
//! and `simple-frame`): what it holds, and what shows over the chats.
use {
    super::{
        simple_plugins::{simple, sized},
        *,
    },
    crate::{Acting, SHELL, ViewAct},
};

const RAIL: &str = "shell/app-rail#rail";

fn names(list: &[&str]) -> Data {
    Data::List(list.iter().map(|name| Data::from(*name)).collect())
}

/// The chat `a`, whose window is `window-7`, with `kept` and `hidden` apps.
fn chats(ws: &mut Workspace, kept: &[&str], hidden: &[&str]) {
    let chat = Data::map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-7".into()),
        ("status", "live".into()),
    ]);
    let bar = Data::map([("kept", names(kept)), ("hidden", names(hidden))]);
    let service = Data::map([
        ("available", true.into()),
        ("chats", Data::List(vec![chat])),
        ("bar", bar),
    ]);
    ws.set_host("chat", service);
}

fn window(dir: &tempfile::TempDir, ws: &mut Workspace, props: &str) {
    let source = format!(
        "return mod {{ tab = {{ title = 'Habits', props = {{ {props} }} }},
            view = function() return ui.text 'habits' end }}"
    );
    write(&dir.path().join("user"), "mods/window-7/main.luau", &source);
    ws.reload();
    sized(ws, 1100, 700);
}

fn has_rail(ws: &Workspace) -> bool {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.slot(RAIL).is_some()
}

/// Whether the bar has a tile for the chat's window.
fn has_tile(ws: &Workspace) -> bool {
    assert!(has_rail(ws));
    format!("{:?}", ws.slot(RAIL).unwrap().view()).contains("app-window-7")
}

#[test]
fn without_an_app_the_bar_has_the_chats_and_the_apps_page() {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, &[], &[]);
    window(&dir, &mut ws, "");
    assert!(!has_tile(&ws));
    let bar = format!("{:?}", ws.slot(RAIL).unwrap().view());
    assert!(
        bar.contains("app-chats") && bar.contains("apps-page"),
        "{bar}"
    );
}

#[test]
fn a_window_that_says_it_is_an_app_is_in_the_bar() {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, &[], &[]);
    window(&dir, &mut ws, "app = true");
    assert!(has_tile(&ws));
    // Taken off, it stays off.
    chats(&mut ws, &[], &["window-7"]);
    sized(&mut ws, 1100, 700);
    assert!(!has_tile(&ws));
}

#[test]
fn a_kept_window_and_a_plugin_are_in_the_bar() {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, &["window-7"], &[]);
    window(&dir, &mut ws, "");
    assert!(has_tile(&ws));
    let (_dir, mut ws) = simple(&["activity"]);
    chats(&mut ws, &[], &[]);
    sized(&mut ws, 1100, 700);
    assert!(has_rail(&ws));
}

#[test]
fn a_launcher_is_too_low_for_the_bar() {
    let (_dir, mut ws) = simple(&["activity"]);
    sized(&mut ws, 680, 184);
    assert!(!has_rail(&ws));
}

#[test]
fn an_app_picked_shows_and_is_dropped_by_taking_it_off() {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, &[], &[]);
    window(&dir, &mut ws, "app = true");
    let app = |ws: &Workspace| {
        let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
        state.get("app").cloned()
    };
    ws.send(SHELL, SHELL, Data::map([("activity", "window-7".into())]));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(app(&ws), Some(Data::from("window-7")));
    ws.send(SHELL, SHELL, Data::map([("drop", "window-7".into())]));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(matches!(app(&ws), None | Some(Data::Nil)));
}

#[test]
fn the_sub_agents_of_a_chat_beside_an_app_show_in_that_chat() {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, &[], &[]);
    window(&dir, &mut ws, "app = true");
    ws.send(SHELL, SHELL, Data::map([("activity", "window-7".into())]));
    let asked = Data::map([
        ("subagents", "a".into()),
        ("window", Data::Integer(7)),
        ("pick", "c3".into()),
    ]);
    ws.send(SHELL, SHELL, asked.clone());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let state = |ws: &Workspace| ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    let opened = state(&ws);
    assert!(matches!(opened.get("app"), None | Some(Data::Nil)));
    assert_eq!(opened.get("panel"), Some(&Data::Bool(true)));
    let current = opened.get("current").cloned();
    assert!(current.is_some());
    // Asked again in the chat shown, it stays the same one.
    ws.send(SHELL, SHELL, asked);
    assert_eq!(state(&ws).get("current").cloned(), current);
}

#[test]
fn a_plugin_s_app_taken_off_leaves_the_bar_to_add_it_back_from() {
    let (_dir, mut ws) = simple(&["activity"]);
    chats(&mut ws, &[], &["in-activity"]);
    sized(&mut ws, 1100, 700);
    assert!(has_rail(&ws));
    for msg in [("menu", ""), ("act", "back-in-activity")] {
        ws.send(RAIL, RAIL, Data::map([(msg.0, msg.1.into())]));
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    }
    let asked = ws.take_outbox();
    assert!(
        format!("{asked:?}").contains("keep_app"),
        "nothing asked the provider to keep it: {asked:?}"
    );
}

#[test]
fn an_app_s_own_menu_keeps_it_and_takes_it_off() {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, &[], &[]);
    window(&dir, &mut ws, "app = true");
    for (kept, label, asks) in [
        (&[][..], "Keep in Activity Bar", "keep_app"),
        (&["window-7"][..], "Remove from Activity Bar", "drop_app"),
    ] {
        chats(&mut ws, kept, &[]);
        sized(&mut ws, 1100, 700);
        ws.send(RAIL, RAIL, Data::map([("menu", "window-7".into())]));
        ws.take_outbox();
        let tree = ws.view_tree(RAIL, &|_| true, &|_, _| None).unwrap();
        let row = tree
            .nodes
            .iter()
            .find(|node| node.name.contains(label))
            .unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
        let Ok(Acting::Send { owner, action }) =
            ws.view_act(RAIL, &|_| true, &row.reference, &ViewAct::Click)
        else {
            panic!("{label} takes no click");
        };
        ws.dispatch(&owner, &action);
        let asked = format!("{:?}", ws.take_outbox());
        assert!(asked.contains(asks), "{asks}: {asked}");
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// Over a chat's window that is no app of its own, and over an app.
#[test]
fn the_pin_over_a_window_keeps_it_and_takes_it_off() {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, &[], &[]);
    window(&dir, &mut ws, "");
    let started = Data::map([
        ("started", 1.into()),
        ("chat", "a".into()),
        ("cwd", "/mods/window-7".into()),
        ("prompt", "Show my issues".into()),
    ]);
    ws.send(SHELL, SHELL, started);
    let click = |ws: &mut Workspace, kept: &[&str], label: &str| {
        chats(ws, kept, &[]);
        sized(ws, 1100, 700);
        ws.take_outbox();
        let tree = ws.view_tree(SHELL, &|_| true, &|_, _| None).unwrap();
        let pin = tree
            .nodes
            .iter()
            .find(|node| node.name.contains(label))
            .unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
        let Ok(Acting::Send { owner, action }) =
            ws.view_act(SHELL, &|_| true, &pin.reference, &ViewAct::Click)
        else {
            panic!("{label} takes no click");
        };
        ws.dispatch(&owner, &action);
        format!("{:?}", ws.take_outbox())
    };
    let (pin, off) = ("Pin to the bar", "Remove from the bar");
    assert!(click(&mut ws, &[], pin).contains("keep_app"));
    assert!(click(&mut ws, &["window-7"], off).contains("drop_app"));
    chats(&mut ws, &["window-7"], &[]);
    ws.send(SHELL, SHELL, Data::map([("activity", "window-7".into())]));
    assert!(click(&mut ws, &["window-7"], off).contains("drop_app"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn an_agent_keeps_or_removes_an_app_only_after_the_user_says_so() {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, &[], &[]);
    window(&dir, &mut ws, "app = true");
    for command in ["keep_app", "remove_app"] {
        let ask = |ws: &mut Workspace, allowed| {
            ws.agent_command(SHELL, command, Some("window-7"), allowed)
        };
        assert!(ask(&mut ws, false).is_err(), "{command}");
        assert!(ask(&mut ws, true).is_ok(), "{command}");
    }
}

#[test]
fn what_opens_over_the_chats_leaves_the_app_and_a_chat_under_one_is_unread() {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, &[], &[]);
    window(&dir, &mut ws, "app = true");
    let state = |ws: &Workspace, key: &str| {
        let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
        state.get(key).cloned()
    };
    for command in ["show-tools", "open-copy", "send-copy", "export-debug"] {
        ws.send(SHELL, SHELL, Data::map([("activity", "window-7".into())]));
        ws.take_outbox();
        assert_eq!(state(&ws, "app"), Some(Data::from("window-7")));
        ws.send(SHELL, SHELL, Data::from(command));
        assert!(ws.problems().is_empty(), "{command}: {:?}", ws.problems());
        assert!(
            matches!(state(&ws, "app"), None | Some(Data::Nil)),
            "{command}"
        );
    }
    ws.send(SHELL, SHELL, Data::map([("activity", "window-7".into())]));
    assert!(matches!(
        state(&ws, "viewing"),
        None | Some(Data::Bool(false))
    ));
}

#[test]
fn an_agent_opens_the_export_panel_while_an_app_shows() {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, &[], &[]);
    window(&dir, &mut ws, "app = true");
    let run = |ws: &mut Workspace, command: &str, value: Option<&str>| {
        let (to, msg) = ws.agent_command(SHELL, command, value, false).unwrap();
        ws.send(&to, &to, msg);
    };
    run(&mut ws, "show_chat", Some("1:a"));
    ws.send(SHELL, SHELL, Data::map([("activity", "window-7".into())]));
    run(&mut ws, "export_debug", None);
    let panel = ws.slot("shell/chat-export#export-1").unwrap();
    assert!(matches!(panel.view(), Some(Node::Popover(popover)) if popover.open));
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    assert!(matches!(state.get("app"), None | Some(Data::Nil)));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn the_frame_keeps_the_status_line_s_widgets() {
    let (_dir, mut ws) = simple(&["activity", "status"]);
    chats(&mut ws, &[], &[]);
    sized(&mut ws, 1100, 700);
    assert!(has_rail(&ws));
    assert!(ws.slot("shell/status-line#status").is_some());
}

#[test]
fn an_app_another_window_takes_off_gives_the_chat_back_as_seen() {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, &[], &[]);
    window(&dir, &mut ws, "app = true");
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("7:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    let state = |ws: &Workspace, key: &str| {
        let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
        state.get(key).cloned()
    };
    // Twice, as it may be added back and taken off again.
    for _ in 0..2 {
        chats(&mut ws, &[], &[]);
        sized(&mut ws, 1100, 700);
        ws.send(SHELL, SHELL, Data::map([("activity", "window-7".into())]));
        assert_eq!(state(&ws, "viewing"), Some(Data::Bool(false)));
        chats(&mut ws, &[], &["window-7"]);
        sized(&mut ws, 1100, 700);
        assert!(matches!(state(&ws, "app"), None | Some(Data::Nil)));
        assert_eq!(state(&ws, "viewing"), Some(Data::from("a")));
    }
}

#[test]
fn a_window_too_low_for_the_bar_keeps_the_app_picked() {
    let (_dir, mut ws) = simple(&["activity"]);
    chats(&mut ws, &[], &[]);
    sized(&mut ws, 1100, 700);
    ws.send(
        SHELL,
        SHELL,
        Data::map([("activity", "in-activity".into())]),
    );
    sized(&mut ws, 680, 184);
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    assert_eq!(state.get("app"), Some(&Data::from("in-activity")));
}
