//! Mods an app loads only as they are first used (`on_mount` in its
//! `moonframe.toml`): Simple's chat windows, of which there is one for each
//! chat ever had and at most one on screen.

use super::*;

const WINDOW: &str = r#"return mod {
    init = function(previous)
        return previous or { n = 0 }, { { to = "provider:started", msg = true } }
    end,
    update = function(state, msg) if msg == "add" then state.n += 1 end end,
    view = function(state, app) return ui.text((app.rows or "none") .. tostring(state.n)) end,
}"#;

fn setup() -> tempfile::TempDir {
    let dir = app(&[]);
    write(
        dir.path(),
        "main.luau",
        r#"return mod {
            view = function(_, app)
                return ui.column {
                    ui.text(table.concat(app.mods, " ")),
                    app.show and ui.mount { app.show, id = "shown" },
                }
            end,
        }"#,
    );
    for name in ["window-1", "window-2", "other"] {
        write(dir.path(), &format!("mods/{name}/main.luau"), WINDOW);
    }
    dir
}

fn open(dir: &tempfile::TempDir) -> Workspace {
    let roots = crate::Roots::from(dir.path()).loading_on_mount(["window-*".to_owned()]);
    Workspace::open_for_window(roots, false, None, Default::default())
}

fn loaded(w: &Workspace, name: &str) -> bool {
    w.slot(name).is_some_and(|slot| slot.view().is_some())
}

#[test]
fn an_unshown_window_neither_starts_nor_draws() {
    let dir = setup();
    let mut w = open(&dir);
    // Only `other` started, and every mod is still listed.
    assert_eq!(w.take_outbox().len(), 1);
    assert!(loaded(&w, "other"));
    assert!(!loaded(&w, "window-1") && !loaded(&w, "window-2"));
    assert_eq!(w.mod_names().collect::<Vec<_>>(), [
        "other", "window-1", "window-2"
    ]);
    let ran = w.views_run();
    w.set_host("rows", Data::from("new"));
    assert_eq!(w.views_run() - ran, 1, "only `other` reads the rows");
    assert!(w.problems().is_empty());
}

#[test]
fn the_shown_copy_starts_alone_and_keeps_up() {
    let dir = setup();
    let mut w = open(&dir);
    w.take_outbox();
    w.set_host("rows", Data::from("new"));
    w.set_host("show", Data::from("window-1"));
    assert_eq!(w.take_outbox().len(), 1);
    assert!(!loaded(&w, "window-1"));
    assert!(
        matches!(w.slot("window-1#shown").unwrap().view(), Some(Node::Text(t)) if t.text == "new0")
    );
    // An edit while it shows reaches it, broken or mended.
    write(dir.path(), "mods/window-1/main.luau", "not valid Luau");
    w.reload();
    assert!(!w.problems().is_empty());
    write(dir.path(), "mods/window-1/main.luau", WINDOW);
    w.reload();
    assert!(w.problems().is_empty(), "{:?}", w.problems());
    assert!(!loaded(&w, "window-1"));
}

#[test]
fn a_message_or_a_window_loads_it() {
    let dir = setup();
    let mut w = open(&dir);
    w.send(SHELL, "window-1", Data::from("add"));
    assert!(matches!(w.slot("window-1").unwrap().view(), Some(Node::Text(t)) if t.text == "none1"));
    assert!(w.prepare_mod_window("window-2").unwrap().view().is_some());
}

#[test]
fn checks_load_them_all() {
    let dir = setup();
    write(dir.path(), "mods/window-2/main.luau", "not valid Luau");
    let roots = crate::Roots::from(dir.path()).loading_on_mount(["window-*".to_owned()]);
    let mut w = Workspace::open(roots, false);
    w.set_strict(true);
    assert!(loaded(&w, "window-1"));
    assert!(!w.problems().is_empty());
}

#[test]
fn a_mod_the_user_overrides_waits_too() {
    let (dir, user) = (setup(), app(&[]));
    let mine = "return mod { view = function() return ui.text 'mine' end }";
    write(user.path(), "mods/window-1/main.luau", mine);
    write(user.path(), "mods/window-2/main.luau", "not valid Luau");
    let roots = crate::Roots::new([dir.path().to_owned(), user.path().to_owned()])
        .loading_on_mount(["window-*".to_owned()]);
    let mut w = Workspace::open_for_window(roots, false, None, Default::default());
    assert_eq!(w.take_outbox().len(), 1, "only `other` started");
    assert!(!loaded(&w, "window-1") && !loaded(&w, "window-2"));
    // The user's copy runs, or the app's under the error of a broken one.
    let first = w.prepare_mod_window("window-1").unwrap().view();
    assert!(matches!(first, Some(Node::Text(t)) if t.text == "mine"));
    let broken = w.prepare_mod_window("window-2").unwrap();
    assert!(matches!(broken.view(), Some(Node::Text(t)) if t.text == "none0"));
    assert!(broken.error().is_some());
}
