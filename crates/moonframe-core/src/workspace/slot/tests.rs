use {
    crate::{Action, Data, ListWindow, Node, SHELL, Slot, Workspace},
    std::fs,
};

pub(super) fn workspace(source: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.luau"), source).unwrap();
    let ws = Workspace::open(dir.path(), false);
    assert!(
        ws.slot(SHELL).unwrap().error().is_none(),
        "{:?}",
        ws.slot(SHELL).unwrap().error()
    );
    (dir, ws)
}

pub(super) fn tokens(slot: &Slot) -> (u64, u64, u64) {
    (
        slot.content_revision().unwrap(),
        slot.interaction_revision().unwrap(),
        slot.appearance_revision().unwrap(),
    )
}

fn shell(ws: &Workspace) -> (u64, u64, u64) {
    tokens(ws.slot(SHELL).unwrap())
}

fn all_changed(old: (u64, u64, u64), new: (u64, u64, u64)) {
    assert_ne!(old.0, new.0);
    assert_ne!(old.1, new.1);
    assert_ne!(old.2, new.2);
}

const BUTTON: &str = r#"
    return mod {
        init = function() return {} end,
        update = function(state, msg) state.clicked = msg end,
        view = function(_, app)
            return ui.button { app.label or "Save", msg = app.target or "first", disabled = app.locked }
        end,
    }
"#;

#[test]
fn clean_hits_and_appearance_only_changes() {
    let (_dir, mut ws) = workspace(BUTTON);
    let before = shell(&ws);
    ws.set_host("unread", Data::Integer(1));
    assert_eq!(shell(&ws), before);
    ws.set_dark(true);
    let after = shell(&ws);
    assert_eq!(before.0, after.0);
    assert_eq!(before.1, after.1);
    assert_ne!(before.2, after.2);
    ws.set_dark(true);
    assert_eq!(shell(&ws), after);
}

#[test]
fn retain_label_but_reject_old_click_at_dispatch() {
    fn click(ws: &mut Workspace, revision: u64) -> bool {
        let slot = ws.slot(SHELL).unwrap();
        if slot.interaction_revision() != Some(revision) {
            return false;
        }
        let Some(Node::Button(button)) = slot.view() else {
            panic!()
        };
        let action = button.action.clone().unwrap();
        ws.dispatch(SHELL, &action);
        true
    }
    let (_dir, mut ws) = workspace(BUTTON);
    let before = shell(&ws);
    ws.set_host("target", Data::from("second"));
    let after = shell(&ws);
    assert_eq!(before.0, after.0);
    assert_eq!(before.2, after.2);
    assert_ne!(before.1, after.1);
    assert!(!click(&mut ws, before.1));
    assert!(click(&mut ws, after.1));
    assert_eq!(
        ws.slot(SHELL).unwrap().state_field("clicked"),
        Some(Data::from("second"))
    );
    let clicked = shell(&ws);
    ws.set_host("label", Data::from("Send"));
    let renamed = shell(&ws);
    all_changed(clicked, renamed);
    ws.set_host("locked", Data::Bool(true));
    all_changed(renamed, shell(&ws));
}

#[test]
fn replacement_reload_and_failed_views_cannot_reuse() {
    let (dir, mut ws) = workspace(BUTTON);
    let before = shell(&ws);
    all_changed(before, shell(&workspace(BUTTON).1));
    ws.reload();
    let loaded = shell(&ws);
    all_changed(before, loaded);
    fs::write(
        dir.path().join("main.luau"),
        "return mod { view = function() error('broken') end }",
    )
    .unwrap();
    ws.reload();
    let slot = ws.slot(SHELL).unwrap();
    assert!(slot.view().is_some());
    assert!(slot.error().is_some());
    assert_eq!(slot.content_revision(), None);
    assert_eq!(slot.appearance_revision(), None);
    assert_eq!(slot.interaction_revision(), None);
    fs::write(dir.path().join("main.luau"), BUTTON).unwrap();
    ws.reload();
    all_changed(loaded, shell(&ws));
}

#[test]
fn live_swap_and_undo_bypass_until_another_checked_draw() {
    let source = r#"return mod { view = function() return ui.text "old" end }"#;
    let (_dir, mut ws) = workspace(source);
    let original = shell(&ws);
    let grant = crate::CaptureGrant {
        owner: SHELL,
        inputs: &[],
    };
    let revision = ws.component_revision(SHELL, grant).unwrap();
    let cap = ws.capture_component(SHELL, &revision, grant).unwrap();
    let mut preview = cap
        .preview_edit(&ws, grant, source, &source.replace("old", "new"))
        .unwrap();
    let mut undo = preview.apply(&mut ws, grant).unwrap();
    assert_eq!(ws.shell.content_revision(), None);
    assert_eq!(ws.shell.interaction_revision(), None);
    undo.undo(&mut ws, grant).unwrap();
    assert_eq!(ws.shell.content_revision(), None);
    ws.reload();
    all_changed(original, shell(&ws));
}

#[test]
fn scoped_rows_including_cached_scroll_back_refresh_bindings() {
    let (_dir, mut ws) = workspace(
        r#"
        return mod { view = function()
            return ui.list { id = "rows", count = 500, row_height = 20,
                row = function(i) return ui.button { "Open", msg = i } end }
        end }
    "#,
    );
    let tail = ListWindow { start: 498, len: 2 };
    let before = shell(&ws);
    assert!(ws.set_list_window(SHELL, "rows", tail));
    let end = shell(&ws);
    all_changed(before, end);
    assert!(!ws.set_list_window(SHELL, "rows", ListWindow {
        start: 498,
        len: 20
    }));
    assert_eq!(shell(&ws), end);
    assert!(ws.set_list_window(SHELL, "rows", ListWindow { start: 0, len: 2 }));
    let first = shell(&ws);
    all_changed(end, first);
    assert!(ws.set_list_window(SHELL, "rows", tail));
    all_changed(first, shell(&ws));
    all_changed(end, shell(&ws));
    let Some(Node::List(list)) = ws.shell.view() else {
        panic!()
    };
    let Node::Button(button) = &list.rows[0] else {
        panic!()
    };
    assert_eq!(
        button.action,
        Some(Action::Send {
            to: None,
            msg: Data::Integer(499)
        })
    );
}

#[test]
fn styles_and_uncertain_inputs_force_full_invalidation() {
    let (_dir, mut ws) = workspace(BUTTON);
    let before = shell(&ws);
    // A pending update hides the style change in ViewCause.
    ws.shell.dirty = Some(crate::ViewCause::Update);
    ws.style_generation += 1;
    ws.render();
    all_changed(before, shell(&ws));

    for source in [
        BUTTON.replace(
            "return mod {",
            r#"return mod { styles = { [".save"] = { padding = 4 } },"#,
        ),
        BUTTON.replace("app.label or \"Save\"", r#"string.rep("x", 129)"#),
        BUTTON.replace("disabled = app.locked", r#"tooltip = "help""#),
    ] {
        let (_dir, mut ws) = workspace(&source);
        let old = shell(&ws);
        ws.set_host("target", Data::from("new"));
        all_changed(old, shell(&ws));
    }
}

#[test]
fn appearance_read_can_change_layout_too() {
    let (_dir, mut ws) = workspace(
        r#"
        return mod { view = function(_, app)
            return ui.button { if app.appearance.dark then "Dark" else "Light", msg = "toggle" }
        end }
    "#,
    );
    let light = shell(&ws);
    ws.set_dark(true);
    all_changed(light, shell(&ws));
}
