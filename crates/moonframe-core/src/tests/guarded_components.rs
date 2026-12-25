//! A component that is `guarded` itself, in a mod that is not.
use super::*;

/// `window` draws `finder`, which asks a provider for whatever it is told
/// to and draws `part`; `notes` sends what it is told to.
fn window() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    for (path, body) in [
        (
            "main.luau",
            r#"return mod { view = function() return ui.column { ui.mount "window", ui.mount "notes" } end }"#,
        ),
        (
            "components/finder.luau",
            r#"local part = use "part"
            return component {
                title = "Finder", example = {}, guarded = true,
                init = function() return {} end,
                update = function(state, msg) return state, { { to = "provider:location", msg = msg } } end,
                build = function() return part { id = "p" } end,
            }"#,
        ),
        (
            "components/part.luau",
            r#"return component {
                title = "Part", example = {},
                init = function() return {} end,
                update = function(state) return state, { { to = "parent", msg = "told" } } end,
                build = function() return ui.text "" end,
            }"#,
        ),
        (
            "mods/window/main.luau",
            r#"local finder, part = use "finder", use "part"
            return mod { view = function() return ui.column { finder { id = "one" }, part { id = "p" } } end }"#,
        ),
        (
            "mods/notes/main.luau",
            r#"return mod { view = function() return ui.text "" end }"#,
        ),
    ] {
        let file = dir.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, body).unwrap();
    }
    let mut ws = Workspace::open(dir.path(), false);
    ws.take_outbox();
    (dir, ws)
}

#[test]
fn only_what_draws_a_guarded_component_reaches_it() {
    let (_dir, mut ws) = window();
    let finder = "window/finder#one";
    for from in ["notes", "shell", "window/part#p", "window/finder#one-more"] {
        ws.send(from, finder, Data::from("find"));
        assert!(ws.take_outbox().is_empty(), "{from}");
    }
    for from in [finder, "window", "provider:location", "app:pick"] {
        ws.send(from, finder, Data::from("find"));
        let out = ws.take_outbox();
        assert_eq!(out.len(), 1, "{from}");
        assert_eq!(out[0].1, finder, "{from}");
    }
    // What it draws tells it too, as `parent`, so no other reaches that.
    let part = "window/finder#one/part#p";
    for from in ["notes", "shell", "window/part#p"] {
        ws.send(from, part, Data::from("typed"));
        assert!(ws.take_outbox().is_empty(), "{from}");
    }
    ws.send(part, part, Data::from("typed"));
    assert_eq!(ws.take_outbox().len(), 1);
}

#[test]
fn one_that_is_alone_does_not_hear_what_draws_it() {
    let (dir, _) = window();
    let file = dir.path().join("components/finder.luau");
    let body = fs::read_to_string(&file).unwrap();
    fs::write(&file, body.replace("guarded = true", "guarded = \"alone\"")).unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    ws.take_outbox();
    let (finder, part) = ("window/finder#one", "window/finder#one/part#p");
    for (from, to) in [("window", finder), ("notes", finder), ("window", part)] {
        ws.send(from, to, Data::from("find"));
        assert!(ws.take_outbox().is_empty(), "{from} to {to}");
    }
    // Its own controls, what it draws and the providers still reach it.
    for from in [finder, part, "provider:location"] {
        ws.send(from, finder, Data::from("find"));
        assert_eq!(ws.take_outbox().len(), 1, "{from}");
    }
}
