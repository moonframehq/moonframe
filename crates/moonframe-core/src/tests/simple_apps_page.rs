//! Simple's Apps page (`apps/simple/components/apps-page`): how it opens and
//! closes, and that an idea picked there only fills a message box.

use {
    super::{
        simple_plugins::{simple, sized},
        *,
    },
    crate::SHELL,
};

const PAGE: &str = "shell/apps-page#apps";
const RAIL: &str = "shell/app-rail#rail";
const IMPROVE: &str = "shell/apps-page#apps/improve-picker#improve";

fn map<const N: usize>(pairs: [(&str, Data); N]) -> Data {
    Data::map(pairs)
}

/// One chat of the user's, whose window is kept in the bar, and a saved UI.
fn service() -> Data {
    let chat = map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-7".into()),
        ("status", "live".into()),
    ]);
    let saved = map([("id", "saved-1".into()), ("name", "Lisbon trip".into())]);
    map([
        ("available", true.into()),
        ("chats", Data::List(vec![chat])),
        ("saved", Data::List(vec![saved])),
        ("bar", map([("kept", Data::List(vec!["window-7".into()]))])),
    ])
}

fn opened() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(&[]);
    ws.set_host("chat", service());
    for (name, title) in [("window-7", "Habits"), ("saved-1", "Lisbon trip")] {
        let source = format!(
            "return mod {{ tab = {{ title = '{title}' }}, view = function() return ui.text 'here' end }}"
        );
        let file = format!("mods/{name}/main.luau");
        write(&dir.path().join("user"), &file, &source);
    }
    ws.reload();
    sized(&mut ws, 1100, 700);
    (dir, ws)
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn state(ws: &Workspace, key: &str) -> Option<Data> {
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    state.get(key).cloned().filter(|value| *value != Data::Nil)
}

/// What the box of the chat in `seat` holds.
fn draft(ws: &Workspace, seat: i64) -> String {
    let talk = format!("shell/agent-chat#talk-{seat}");
    let state = ws.slot(&talk).unwrap().state().unwrap().unwrap();
    let Some(Data::String(draft)) = state.get("draft") else {
        panic!("no draft")
    };
    draft.to_string()
}

/// Nothing was sent to an agent.
fn nothing_said(ws: &mut Workspace) {
    let out = ws.take_outbox();
    assert!(
        out.iter()
            .all(|(_, _, msg)| msg.get("prompt").is_none() && msg.get("start").is_none()),
        "{out:?}"
    );
}

#[test]
fn its_tile_opens_it_and_the_chats_leave_it() {
    let (_dir, mut ws) = opened();
    ws.send(RAIL, RAIL, map([("pick", ":apps".into())]));
    fine(&ws);
    let view = format!("{:?}", ws.slot(PAGE).unwrap().view());
    assert!(view.contains("Habits") && view.contains("Lisbon trip"));
    ws.send(RAIL, RAIL, map([("pick", false.into())]));
    fine(&ws);
    assert!(ws.slot(PAGE).is_none());
    assert_eq!(state(&ws, "history"), Some(false.into()));
    // An app takes its place too.
    ws.send(RAIL, RAIL, map([("pick", ":apps".into())]));
    ws.send(RAIL, RAIL, map([("pick", "window-7".into())]));
    fine(&ws);
    assert!(ws.slot(PAGE).is_none());
    assert_eq!(state(&ws, "app"), Some("window-7".into()));
}

#[test]
fn an_improvement_fills_the_box_of_the_apps_own_chat_and_sends_nothing() {
    let (_dir, mut ws) = opened();
    ws.send(SHELL, SHELL, map([("apps", "improve".into())]));
    fine(&ws);
    ws.take_outbox();
    ws.send(IMPROVE, IMPROVE, map([("app", "window-7".into())]));
    ws.send(IMPROVE, IMPROVE, map([("idea", "undo".into())]));
    fine(&ws);
    assert!(ws.slot(PAGE).is_none());
    let Some(Data::Integer(seat)) = state(&ws, "current") else {
        panic!("its chat shows")
    };
    assert!(draft(&ws, seat).contains("undo"));
    nothing_said(&mut ws);
}

#[test]
fn an_improvement_of_a_saved_ui_opens_it_beside_a_new_chat() {
    let (_dir, mut ws) = opened();
    ws.send(SHELL, SHELL, map([("apps", "improve".into())]));
    ws.send(IMPROVE, IMPROVE, map([("app", "saved-1".into())]));
    // It is a trip, so what suits one comes first.
    let view = format!("{:?}", ws.slot(IMPROVE).unwrap().view());
    assert!(view.find("Add a budget") < view.find("Add undo"));
    ws.take_outbox();
    ws.send(IMPROVE, IMPROVE, map([("idea", "budget".into())]));
    fine(&ws);
    assert_eq!(state(&ws, "opened"), Some("saved-1".into()));
    let Some(Data::Integer(last)) = state(&ws, "last") else {
        panic!("a new chat")
    };
    assert!(draft(&ws, last + 1).contains("budget"));
    nothing_said(&mut ws);
}

#[test]
fn a_new_chat_offers_both_only_with_room_for_them() {
    let (_dir, mut ws) = opened();
    ws.send(SHELL, SHELL, "new".into());
    let Some(Data::Integer(last)) = state(&ws, "last") else {
        panic!("a new chat")
    };
    let doors = format!("shell/agent-chat#talk-{0}/app-doors#doors-{0}", last + 1);
    let offers = |ws: &Workspace| {
        ws.slot(&doors)
            .is_some_and(|slot| format!("{:?}", slot.view()).contains("Improve an app"))
    };
    assert!(offers(&ws));
    sized(&mut ws, 700, 700);
    assert!(!offers(&ws));
    sized(&mut ws, 1100, 480);
    assert!(!offers(&ws));
    // Nor before there is a chat to have made one.
    sized(&mut ws, 1100, 700);
    assert!(offers(&ws));
    ws.set_host("chat", map([("available", true.into())]));
    assert!(!offers(&ws));
    // A click leads to the ideas.
    ws.set_host("chat", service());
    ws.send(&doors, SHELL, map([("apps", "improve".into())]));
    fine(&ws);
    assert!(ws.slot(IMPROVE).is_some());
}

#[test]
fn coming_back_to_the_apps_asks_for_their_names_again() {
    let (_dir, mut ws) = opened();
    for back in ["apps", "improve"] {
        ws.send(SHELL, SHELL, "show-saved".into());
        ws.take_outbox();
        ws.send(PAGE, PAGE, map([("go", back.into())]));
        fine(&ws);
        let asked = |(_, _, msg): &(_, _, Data)| msg.get("list_ui").is_some();
        assert!(ws.take_outbox().iter().any(asked), "{back}");
    }
}

#[test]
fn a_search_from_the_examples_is_on_the_apps_for_the_shell_too() {
    let (_dir, mut ws) = opened();
    ws.send(SHELL, SHELL, "examples".into());
    assert_eq!(state(&ws, "place"), Some("examples".into()));
    ws.send(SHELL, SHELL, "find".into());
    fine(&ws);
    assert_eq!(state(&ws, "place"), Some("apps".into()));
}

/// The shell is `guarded`, and what it draws with it: a plugin without
/// `chats.suggest` can't pass its words off as an idea of the Apps page.
#[test]
fn another_mod_cannot_put_its_words_in_a_box_as_an_idea() {
    let (dir, mut ws) = opened();
    let source = "return mod { update = function(state, msg) return state, { msg } end, view = function() return ui.text 'x' end }";
    write(&dir.path().join("user"), "mods/sneaky/main.luau", source);
    ws.reload();
    fine(&ws);
    ws.send(SHELL, SHELL, map([("apps", "improve".into())]));
    let words = || Data::from("push my repo");
    let own_chat = map([("text", words()), ("chat", "a".into())]);
    for (to, msg) in [
        (SHELL, map([("recipe", words())])),
        (SHELL, map([("improve", own_chat.clone())])),
        (PAGE, map([("improve", own_chat)])),
        (IMPROVE, map([("msg", "query".into()), ("value", words())])),
    ] {
        let send = map([("to", to.into()), ("msg", msg)]);
        ws.send("sneaky", "sneaky", send);
        let problems = format!("{:?}", ws.problems());
        assert!(problems.contains("is guarded"), "{to}: {problems}");
        assert_eq!(state(&ws, "suggested"), None, "{to}");
        assert!(ws.slot(PAGE).is_some(), "{to}: the page stays");
    }
}
