//! APP.md stays outside the serialized state, including incomplete drafts.
use super::*;

fn editor(ws: &mut Workspace) -> Data {
    ws.send(BOOKMARK, BOOKMARK, "spec-open".into());
    let sent = settle(ws);
    let read = find(&sent, "read_app_spec");
    assert_eq!(read.get("read_app_spec"), Some(&"a".into()));
    read.get("id").unwrap().clone()
}

fn loaded(ws: &mut Workspace, request: Data) {
    let ready = map([
        ("action", "read_app_spec".into()),
        ("ok", true.into()),
        ("reply", request),
        ("base", "v2".into()),
        ("spec", "Private original".into()),
    ]);
    ws.send(BOOKMARK, BOOKMARK, ready);
    settle(ws);
}

fn open(ws: &mut Workspace) {
    show(ws);
    settle(ws);
    ws.send(BOOKMARK, BOOKMARK, "toggle".into());
    let sent = settle(ws);
    assert!(sent.iter().all(|m| m.get("read_app_spec").is_none()));
    assert!(text(ws, BOOKMARK).contains("App Requirements"));
}

#[test]
fn requirements_are_loaded_on_demand_and_saved_with_the_current_state() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    open(&mut ws);
    let request = editor(&mut ws);
    loaded(&mut ws, request.clone());
    assert!(text(&ws, BOOKMARK).contains("Private original"));
    ws.send("window-1#shown", "window-1#shown", "tick".into());
    let typed = map([
        ("msg", "spec-text".into()),
        ("value", "Private draft".into()),
    ]);
    ws.send(BOOKMARK, BOOKMARK, typed);
    assert!(text(&ws, BOOKMARK).contains("Private draft"));
    let persisted = ws.slot(BOOKMARK).unwrap().state().unwrap().unwrap();
    assert!(!format!("{persisted:?}").contains("Private"));
    ws.send(BOOKMARK, BOOKMARK, "spec-save".into());
    let sent = settle(&mut ws);
    let save = find(&sent, "write_app_spec");
    assert_eq!(save.get("write_app_spec"), Some(&"a".into()));
    assert_eq!(save.get("base"), Some(&"v2".into()));
    assert_eq!(save.get("spec"), Some(&"Private draft".into()));
    assert_eq!(ticks(save), Some(Data::Integer(1)));
    let result = |ok: bool| {
        map([
            ("action", "write_app_spec".into()),
            ("reply", request.clone()),
            ("ok", ok.into()),
            ("error", "Changed elsewhere".into()),
        ])
    };
    ws.send(BOOKMARK, BOOKMARK, result(false));
    let view = text(&ws, BOOKMARK);
    assert!(view.contains("Changed elsewhere") && view.contains("Private draft"));
    ws.send(BOOKMARK, BOOKMARK, "spec-save".into());
    settle(&mut ws);
    ws.send(BOOKMARK, BOOKMARK, result(true));
    find(&settle(&mut ws), "versions_of");
    assert!(!text(&ws, BOOKMARK).contains("Private draft"));
}

#[test]
fn a_closed_editor_ignores_old_replies_and_asks_before_discarding() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    open(&mut ws);
    let first = editor(&mut ws);
    ws.send(BOOKMARK, BOOKMARK, "cancel".into());
    let second = editor(&mut ws);
    loaded(&mut ws, first);
    assert!(!text(&ws, BOOKMARK).contains("Private original"));
    loaded(&mut ws, second);
    let typed = map([("msg", "spec-text".into()), ("value", "Unsaved".into())]);
    ws.send(BOOKMARK, BOOKMARK, typed);
    ws.send(BOOKMARK, BOOKMARK, "close".into());
    assert!(text(&ws, BOOKMARK).contains("Discard Changes"));
    ws.send(BOOKMARK, BOOKMARK, "spec-discard".into());
    assert!(!text(&ws, BOOKMARK).contains("Unsaved"));
    assert!(
        settle(&mut ws)
            .iter()
            .all(|m| m.get("write_app_spec").is_none())
    );
}
