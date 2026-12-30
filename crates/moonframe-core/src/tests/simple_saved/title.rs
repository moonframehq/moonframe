//! The chat's title in Simple's bar, and the form a click on it opens.

use super::*;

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
    assert_eq!(
        find(&sent, "new_folder").get("new_folder"),
        Some(&"Sport".into())
    );
    let made = answer("new_folder", [("folder", "folder-2".into())]);
    ws.send(BOOKMARK, BOOKMARK, made);
    let sent = settle(&mut ws);
    assert_eq!(find(&sent, "move").get("folder"), Some(&"folder-2".into()));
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
