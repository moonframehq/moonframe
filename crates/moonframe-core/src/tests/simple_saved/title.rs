//! The chat's title in Simple's bar, and the form a click on it opens.

use {
    super::*,
    crate::{KeyAnswer, Pressed},
};

/// The answer to `action`, with `fields` too.
fn answer<const N: usize>(action: &str, fields: [(&'static str, Data); N]) -> Data {
    let mut all = vec![("action", action.into()), ("ok", true.into())];
    all.extend(fields);
    Data::map(all)
}

fn open(ws: &mut Workspace) {
    ws.send(BOOKMARK, BOOKMARK, "toggle".into());
    let sent = settle(ws);
    assert_eq!(
        find(&sent, "about_chat").get("about_chat"),
        Some(&"a".into())
    );
    ws.send(
        BOOKMARK,
        BOOKMARK,
        answer("about_chat", [("named", false.into())]),
    );
}

fn typed(ws: &mut Workspace, name: &str) {
    let msg = map([("msg", "called".into()), ("value", name.into())]);
    ws.send(BOOKMARK, BOOKMARK, msg);
}

fn launched() -> (tempfile::TempDir, Workspace) {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    show(&mut ws);
    settle(&mut ws);
    (user, ws)
}

#[test]
fn a_name_typed_is_kept_as_the_panel_closes_and_not_on_escape() {
    let (_user, mut ws) = launched();
    let renames = |ws: &mut Workspace| {
        let sent = settle(ws);
        let ask = sent.iter().find(|msg| msg.get("rename_chat").is_some());
        ask.map(|ask| ask.get("name").cloned().unwrap())
    };
    // The title is what opens it.
    assert!(text(&ws, BOOKMARK).contains("chat-title"));
    open(&mut ws);
    ws.send(BOOKMARK, BOOKMARK, "close".into());
    assert_eq!(renames(&mut ws), None, "nothing was typed");

    open(&mut ws);
    typed(&mut ws, " Morning runs ");
    ws.send(BOOKMARK, BOOKMARK, "cancel".into());
    assert_eq!(renames(&mut ws), None, "Escape keeps the old one");

    for how in ["close", "rename", "toggle"] {
        open(&mut ws);
        typed(&mut ws, " Morning runs ");
        ws.send(BOOKMARK, BOOKMARK, how.into());
        assert_eq!(renames(&mut ws), Some("Morning runs".into()), "{how}");
    }

    // Emptied, only a name the user gave goes.
    open(&mut ws);
    typed(&mut ws, "");
    ws.send(BOOKMARK, BOOKMARK, "close".into());
    assert_eq!(renames(&mut ws), None);
    open(&mut ws);
    ws.send(
        BOOKMARK,
        BOOKMARK,
        answer("about_chat", [("named", true.into())]),
    );
    typed(&mut ws, "");
    ws.send(BOOKMARK, BOOKMARK, "close".into());
    assert_eq!(renames(&mut ws), Some("".into()));
}

#[test]
fn a_chat_goes_in_a_folder_there_is_or_a_new_one() {
    let (_user, mut ws) = launched();
    open(&mut ws);
    ws.send(BOOKMARK, BOOKMARK, map([("pick", "folder-1".into())]));
    let sent = settle(&mut ws);
    assert_eq!(find(&sent, "move").get("folder"), Some(&"folder-1".into()));
    ws.send(BOOKMARK, BOOKMARK, map([("pick", "none".into())]));
    let sent = settle(&mut ws);
    assert_eq!(find(&sent, "move").get("folder"), Some(&false.into()));

    ws.send(BOOKMARK, BOOKMARK, map([("pick", "new".into())]));
    let name = map([("msg", "filing".into()), ("value", "Sport".into())]);
    ws.send(BOOKMARK, BOOKMARK, name);
    ws.send(BOOKMARK, BOOKMARK, "file".into());
    let sent = settle(&mut ws);
    // With the chat, which may not show anymore when the answer comes.
    let ask = map([("new_folder", "Sport".into()), ("chat", "a".into())]);
    assert_eq!(find(&sent, "new_folder"), &ask);
    let made = answer("new_folder", [("folder", "folder-2".into())]);
    ws.send(BOOKMARK, BOOKMARK, made);
    find(&settle(&mut ws), "about_chat");
    assert_eq!(state(&ws, "filing"), None);
}

#[test]
fn a_name_typed_before_an_older_version_is_picked_is_kept_too() {
    let (_user, mut ws) = launched();
    open(&mut ws);
    typed(&mut ws, "Morning runs");
    ws.send(BOOKMARK, BOOKMARK, map([("use", "v1".into())]));
    settle(&mut ws);
    let done = answer("use_version", [
        ("mod", "window-1".into()),
        ("title", "Plan my runs".into()),
        ("version", "v1".into()),
        ("replaced", "v2".into()),
    ]);
    ws.send(BOOKMARK, BOOKMARK, done);
    let sent = settle(&mut ws);
    assert_eq!(
        find(&sent, "rename_chat").get("name"),
        Some(&"Morning runs".into())
    );
}

#[test]
fn a_name_let_go_stays_so_after_undo_and_one_refused_can_be_sent_again() {
    let (_user, mut ws) = launched();
    open(&mut ws);
    typed(&mut ws, "Morning runs");
    ws.send(BOOKMARK, BOOKMARK, "cancel".into());
    let undone = answer("use_version", [
        ("mod", "window-1".into()),
        ("reply", "undo".into()),
    ]);
    ws.send(BOOKMARK, BOOKMARK, undone);
    let sent = settle(&mut ws);
    assert!(sent.iter().all(|msg| msg.get("rename_chat").is_none()));

    open(&mut ws);
    typed(&mut ws, "Morning runs");
    ws.send(BOOKMARK, BOOKMARK, "rename".into());
    find(&settle(&mut ws), "rename_chat");
    let refused = map([
        ("action", "rename_chat".into()),
        ("ok", false.into()),
        ("error", "The disk is full".into()),
    ]);
    ws.send(BOOKMARK, BOOKMARK, refused);
    assert!(text(&ws, BOOKMARK).contains("The disk is full"));
    ws.send(BOOKMARK, BOOKMARK, "rename".into());
    find(&settle(&mut ws), "rename_chat");
}

/// What Escape sends while the panel is open, before any field hears it.
fn escape(ws: &Workspace) -> Data {
    fn popover(node: &Node) -> Option<&crate::Popover> {
        match node {
            Node::Popover(popover) => Some(popover),
            Node::Stack(stack) => stack.children.iter().find_map(popover),
            _ => None,
        }
    }
    let view = ws.slot(BOOKMARK).unwrap().view().unwrap();
    let panel = popover(view).unwrap();
    let pressed = Pressed {
        key: "escape",
        text: None,
        ctrl: false,
        alt: false,
        shift: false,
        cmd: false,
    };
    match (panel.keys).answer(panel.dismiss.as_ref(), &pressed, true, true, false) {
        KeyAnswer::Send(msg) | KeyAnswer::SendOnce(msg) => msg.clone(),
        other => panic!("{other:?}"),
    }
}

fn state(ws: &Workspace, key: &str) -> Option<Data> {
    let state = ws.slot(BOOKMARK).unwrap().state().unwrap().unwrap();
    state.get(key).cloned()
}

fn filing(ws: &mut Workspace, name: &str) {
    ws.send(BOOKMARK, BOOKMARK, map([("pick", "new".into())]));
    let name = map([("msg", "filing".into()), ("value", name.into())]);
    ws.send(BOOKMARK, BOOKMARK, name);
}

#[test]
fn escape_lets_a_new_folder_go_first_and_keeps_the_name_typed() {
    let (_user, mut ws) = launched();
    open(&mut ws);
    typed(&mut ws, "Morning runs");
    filing(&mut ws, "Sp");
    let msg = escape(&ws);
    ws.send(BOOKMARK, BOOKMARK, msg);
    assert_eq!(state(&ws, "open"), Some(true.into()));
    assert_eq!(state(&ws, "called"), Some("Morning runs".into()));
    assert_eq!(state(&ws, "filing"), None);
    let msg = escape(&ws);
    ws.send(BOOKMARK, BOOKMARK, msg);
    assert_eq!(state(&ws, "open"), Some(false.into()));
}

#[test]
fn a_refused_folder_name_stays_to_be_mended_also_once_closed() {
    let refused = || {
        map([
            ("action", "new_folder".into()),
            ("ok", false.into()),
            ("error", "There is already a folder named “Sport”.".into()),
        ])
    };
    let (_user, mut ws) = launched();
    open(&mut ws);
    filing(&mut ws, "Sport");
    ws.send(BOOKMARK, BOOKMARK, "file".into());
    find(&settle(&mut ws), "new_folder");
    // Pressed again before the answer, it is not asked twice.
    ws.send(BOOKMARK, BOOKMARK, "file".into());
    assert!((settle(&mut ws).iter()).all(|msg| msg.get("new_folder").is_none()));
    ws.send(BOOKMARK, BOOKMARK, refused());
    assert_eq!(state(&ws, "filing"), Some("Sport".into()));
    assert!(text(&ws, BOOKMARK).contains("There is already a folder"));

    ws.send(BOOKMARK, BOOKMARK, "file".into());
    find(&settle(&mut ws), "new_folder");
    ws.send(BOOKMARK, BOOKMARK, "close".into());
    ws.send(BOOKMARK, BOOKMARK, refused());
    assert_eq!(state(&ws, "open"), Some(true.into()));
    assert_eq!(state(&ws, "filing"), Some("Sport".into()));
}

#[test]
fn a_name_emptied_before_the_history_answers_is_taken_back() {
    let (_user, mut ws) = launched();
    ws.send(BOOKMARK, BOOKMARK, "toggle".into());
    settle(&mut ws);
    typed(&mut ws, "");
    ws.send(BOOKMARK, BOOKMARK, "close".into());
    let sent = settle(&mut ws);
    assert_eq!(find(&sent, "rename_chat").get("name"), Some(&"".into()));
}

#[test]
fn the_window_as_it_is_now_is_always_among_the_versions_shown() {
    let (_user, mut ws) = launched();
    open(&mut ws);
    let version = |id: usize, now: usize| {
        map([
            ("id", format!("v{id}").as_str().into()),
            ("title", format!("Version {id}").as_str().into()),
            ("ago", 60.into()),
            ("current", (id == now).into()),
        ])
    };
    for (now, shown) in [(1, [1, 2, 3]), (3, [1, 2, 3]), (5, [1, 2, 5])] {
        let list = (1..=6).map(|id| version(id, now)).collect();
        let told = answer("versions_of", [("list", Data::List(list))]);
        ws.send(BOOKMARK, BOOKMARK, told);
        let panel = text(&ws, BOOKMARK);
        let there: Vec<usize> = (1..=6)
            .filter(|id| panel.contains(&format!("Version {id}")))
            .collect();
        assert_eq!(there, shown, "{now} is now");
    }
}
