//! A plugin has Simple go to where it is (`app:show`) as it is turned on or on
//! the user's click, and Simple says what it opened, with the way back.

use {
    super::{
        plugin_packages::{data, host},
        simple_plugins::{shown, sized},
        *,
    },
    crate::{Action, AppLayer, Roots, SHELL},
    serde_json::{Value, json},
    std::path::PathBuf,
};

/// A mod of `region` that says where it is as it is turned on, and as it is
/// sent `{ go = ... }`.
fn greets(region: &str) -> String {
    format!(
        "return mod {{
            region = '{region}',
            title = 'Desk',
            subscribe = {{ 'app/turned-on' }},
            init = function(previous) return previous or {{}} end,
            update = function(state, msg)
                if msg.topic then return state, {{ {{ to = 'app:show', msg = {{ text = 'Here it is.' }} }} }} end
                if msg.go then return state, {{ {{ to = 'app:show', msg = msg.go }} }} end
                state.answer = msg
                return state
            end,
            view = function() return ui.text 'here' end,
        }}"
    )
}

/// Simple with the package `desk`, whose mod is in `region`.
fn simple(region: &str) -> (tempfile::TempDir, PathBuf, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let desk = dir.path().join("desk");
    write(&desk, "mods/desk/main.luau", &greets(region));
    let other = "return mod { region = 'settings', view = function() return ui.text 'x' end }";
    write(&desk, "mods/desk-settings/main.luau", other);
    write(
        &dir.path().join("rival"),
        "mods/rival/main.luau",
        &greets(region),
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let packages = [
        root.join("examples/projects"),
        desk.clone(),
        dir.path().join("rival"),
    ];
    let user = dir.path().join("user");
    let roots = Roots::profile(root.join("app"), packages, Some(app), None, user);
    let mut ws = Workspace::open_for_window(roots, false, None, Default::default());
    let chat = json!({
        "id": "a", "owner": SHELL, "cwd": "/mods/window-1", "status": "live",
        "view": { "status": "idle", "title": "Turn on Desk" },
    });
    host(
        &mut ws,
        "chat",
        json!({ "available": true, "chats": [chat] }),
    );
    sized(&mut ws, 1180, 760);
    send(&mut ws, json!({ "open": { "chat": "a", "window": 1 } }));
    ws.take_outbox();
    (dir, desk, ws)
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn send(ws: &mut Workspace, msg: Value) {
    ws.send(SHELL, SHELL, data(msg));
    fine(ws);
}

fn current(ws: &Workspace) -> Option<Data> {
    ws.topic("simple/chats").unwrap().get("current").cloned()
}

/// What the note says, with its button; nothing without one.
pub(super) fn note(ws: &Workspace) -> String {
    fn walk(node: &Node, within: bool, out: &mut Vec<String>) {
        match node {
            Node::Overlay(overlay) if overlay.open => walk(&overlay.content, true, out),
            Node::Stack(stack) => stack
                .children
                .iter()
                .for_each(|child| walk(child, within, out)),
            Node::Text(text) if within => out.push(text.text.to_string()),
            Node::Button(button) if within => out.push(button.label.clone()),
            _ => {},
        }
    }
    let mut out = Vec::new();
    walk(ws.slot(SHELL).unwrap().view().unwrap(), false, &mut out);
    out.join(" | ")
}

fn turn_on(ws: &mut Workspace, desk: &Path) {
    assert!(ws.plugin_turned_on(desk));
    fine(ws);
}

#[test]
fn home_opens_with_a_note_and_the_way_back() {
    let (_dir, desk, mut ws) = simple("home");
    assert!(!ws.shown().contains("desk"));
    turn_on(&mut ws, &desk);
    assert!(ws.shown().contains("desk"));
    assert_eq!(current(&ws), None);
    assert_eq!(
        note(&ws),
        "Opened Home | Desk is on | Here it is. | Back to chat"
    );
    send(&mut ws, json!({ "shown_note": "back" }));
    assert_eq!(current(&ws), Some("a".into()));
    assert!(!note(&ws).contains("Desk is on"));
}

#[test]
fn the_note_goes_once_dismissed_or_left() {
    let (_dir, desk, mut ws) = simple("home");
    turn_on(&mut ws, &desk);
    send(&mut ws, json!({ "shown_note": "close" }));
    assert!(ws.shown().contains("desk"), "Home stays");
    assert!(!note(&ws).contains("Desk is on"));
    turn_on(&mut ws, &desk);
    send(&mut ws, json!("new"));
    send(&mut ws, json!("home"));
    assert!(!note(&ws).contains("Desk is on"));
}

#[test]
fn back_returns_to_the_same_place_of_earlier_chats() {
    let (_dir, desk, mut ws) = simple("home");
    let place = |ws: &Workspace| {
        let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
        let of = |key: &str| state.get(key).cloned().filter(|value| *value != Data::Nil);
        (of("history"), of("place"))
    };
    send(&mut ws, json!("show-saved"));
    let saved = (Some(true.into()), Some("saved".into()));
    assert_eq!(place(&ws), saved);
    turn_on(&mut ws, &desk);
    assert_eq!(place(&ws).0, Some(false.into()));
    send(&mut ws, json!({ "shown_note": "back" }));
    assert_eq!(place(&ws), saved);
}

#[test]
fn one_beside_every_chat_or_in_the_status_line_moves_nobody() {
    for region in ["chat", "status"] {
        let (_dir, desk, mut ws) = simple(region);
        send(&mut ws, json!("home"));
        turn_on(&mut ws, &desk);
        assert_eq!(note(&ws), "Desk is on | Here it is.", "{region}");
        let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
        assert_eq!(state.get("home"), Some(&true.into()), "{region}");
    }
}

#[test]
fn back_returns_to_a_new_chat_in_the_worktree_picked_for_it() {
    let (_dir, desk, mut ws) = simple("home");
    send(&mut ws, json!({ "worktree": "/made/fix" }));
    let folder = |ws: &Workspace| {
        let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
        state.get("folder")?.get("path").cloned()
    };
    assert_eq!(folder(&ws), Some("/made/fix".into()));
    turn_on(&mut ws, &desk);
    assert_eq!(folder(&ws), None);
    send(&mut ws, json!({ "shown_note": "back" }));
    assert_eq!(folder(&ws), Some("/made/fix".into()));
}

#[test]
fn it_shows_over_a_home_of_the_users_own() {
    let (dir, desk, mut ws) = simple("home");
    let user = dir.path().join("user");
    let own = "return mod { view = function() return ui.text 'mine' end }";
    write(&user, "mods/saved-1/main.luau", own);
    ws.reload();
    host(
        &mut ws,
        "chat",
        json!({ "available": true, "chats": [], "saved": [{ "id": "saved-1", "name": "Mine" }] }),
    );
    send(&mut ws, json!({ "start_with": "saved-1" }));
    send(&mut ws, json!("home"));
    assert!(!ws.shown().contains("desk"), "the user's own is Home");
    turn_on(&mut ws, &desk);
    assert!(ws.shown().contains("desk"));
    send(&mut ws, json!("home"));
    assert!(!ws.shown().contains("desk"), "theirs is back");
}

#[test]
fn an_app_and_a_panel_and_a_header_open_too() {
    let (_dir, desk, mut ws) = simple("activity");
    turn_on(&mut ws, &desk);
    let copy = |ws: &Workspace| ws.shown().iter().any(|name| name.starts_with("desk#"));
    assert!(copy(&ws), "{:?}", ws.shown());
    assert!(note(&ws).contains("Opened Desk"));
    // A click in its app is one in the mod, which is there already.
    let copied = ws
        .shown()
        .iter()
        .find(|name| name.starts_with("desk#"))
        .unwrap()
        .to_string();
    let msg = data(json!({ "go": { "text": "Still here." } }));
    ws.dispatch_press(&copied, &Action::Send { to: None, msg });
    fine(&ws);
    assert!(note(&ws).contains("Still here.") && !note(&ws).contains("Back to chat"));
    turn_on(&mut ws, &desk);
    send(&mut ws, json!({ "activity": false }));
    assert!(!copy(&ws) && !note(&ws).contains("Desk is on"));
    turn_on(&mut ws, &desk);
    send(&mut ws, json!({ "shown_note": "back" }));
    assert!(!copy(&ws));
    assert_eq!(current(&ws), Some("a".into()));

    let (_dir, desk, mut ws) = simple("right");
    send(&mut ws, json!({ "panel": false }));
    send(&mut ws, json!("home"));
    turn_on(&mut ws, &desk);
    // Not the tab of the plugin before it.
    assert!(ws.shown().contains("desk"), "{:?}", ws.shown());

    let (_dir, desk, mut ws) = simple("sidebar");
    send(&mut ws, json!({ "sidebar": false }));
    turn_on(&mut ws, &desk);
    assert_eq!(shown(&ws), ["sidebar"]);

    let (_dir, desk, mut ws) = simple("header");
    turn_on(&mut ws, &desk);
    assert_eq!(ws.topic("simple/header-open"), Some(&"desk".into()));
}

#[test]
fn a_panel_opened_beside_the_chat_has_a_way_back() {
    for (region, side) in [("right", "panel"), ("sidebar", "sidebar")] {
        let (_dir, desk, mut ws) = simple(region);
        let shows = |ws: &Workspace| ws.shown().contains("desk");
        send(&mut ws, json!({ side: false }));
        assert!(!shows(&ws), "{region}");
        turn_on(&mut ws, &desk);
        assert!(shows(&ws), "{region}");
        // They are in their chat still.
        assert!(note(&ws).ends_with("Here it is. | Back"), "{}", note(&ws));
        ws.take_outbox();
        send(&mut ws, json!({ "shown_note": "back" }));
        assert!(!shows(&ws), "{region}");
        assert_eq!(current(&ws), Some("a".into()));

        // Closed by the user, there is nothing left to say.
        turn_on(&mut ws, &desk);
        send(&mut ws, json!({ side: false }));
        assert_eq!(note(&ws), "", "{region}");
    }
}

#[test]
fn a_later_request_for_another_tab_wins() {
    let (_dir, desk, mut ws) = simple("right");
    let chat = json!({
        "id": "a", "owner": SHELL, "cwd": "/mods/window-1", "status": "live",
        "view": { "status": "idle", "title": "Turn on Desk", "subagents": [] },
    });
    host(
        &mut ws,
        "chat",
        json!({ "available": true, "chats": [chat] }),
    );
    let ask = |ws: &mut Workspace| send(ws, json!({ "subagents": "a", "window": 1 }));
    for _ in 0..2 {
        turn_on(&mut ws, &desk);
        assert!(ws.shown().contains("desk"));
        ask(&mut ws);
        assert!(!ws.shown().contains("desk"), "the sub-agents are in front");
        assert_eq!(note(&ws), "");
    }
}

#[test]
fn only_turning_it_on_or_the_users_click_moves_them() {
    let (_dir, _desk, mut ws) = simple("home");
    let go = |fields: Value| data(json!({ "go": fields }));
    let refused = |ws: &Workspace| {
        let error = ws.slot("desk").unwrap().error();
        error.is_some_and(|error| error.to_string().contains("app:show"))
    };
    // A timer, a topic or a provider's answer: nobody clicked.
    ws.send("desk", "desk", go(json!({ "text": "Look" })));
    assert!(refused(&ws));
    assert_eq!(current(&ws), Some("a".into()));
    // With a reply the plugin hears why.
    ws.send("desk", "desk", go(json!({ "reply": { "msg": "done" } })));
    fine(&ws);
    let state = ws.slot("desk").unwrap().state().unwrap().unwrap();
    assert_eq!(state.get("answer").unwrap().get("ok"), Some(&false.into()));

    let press = |ws: &mut Workspace, fields: Value| {
        let msg = go(fields);
        ws.dispatch_press("desk", &Action::Send { to: None, msg });
    };
    for bad in ["rival", "desk-settings", "nobody"] {
        press(&mut ws, json!({ "mod": bad }));
        assert!(refused(&ws), "{bad}");
        assert_eq!(current(&ws), Some("a".into()), "{bad}");
    }
    press(&mut ws, json!({}));
    fine(&ws);
    assert_eq!(current(&ws), None);
    // They know what they clicked: nothing to say.
    assert_eq!(note(&ws), "");
}

#[test]
fn an_app_that_goes_nowhere_tells_no_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let desk = dir.path().join("desk");
    write(&desk, "mods/desk/main.luau", &greets("right"));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::with_packages(root.join("app"), [desk.clone()], None);
    let mut ws = Workspace::open(roots, false);
    assert!(!ws.plugin_turned_on(&desk));
    assert!(ws.slot("desk").unwrap().error().is_none());
}
