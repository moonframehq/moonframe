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

#[test]
fn a_shown_copy_says_which_tab_its_mod_offers() {
    let dir = setup();
    // The shell lays out what the window asks for, as Simple's does.
    write(
        dir.path(),
        "main.luau",
        r#"return mod {
            view = function(_, app)
                local width = "none"
                for _, kind in app.kinds do
                    if kind.kind == "mod:window-1" then width = kind.props.width end
                end
                return ui.column {
                    ui.text("asked for " .. tostring(width)),
                    app.show and ui.mount { app.show, id = "shown" },
                }
            end,
        }"#,
    );
    let window = |width: u32| {
        let tab = format!("return mod {{ tab = {{ props = {{ width = {width} }} }},");
        write(
            dir.path(),
            "mods/window-1/main.luau",
            &WINDOW.replace("return mod {", &tab),
        );
    };
    let asked = |w: &Workspace, width: &str| {
        let view = format!("{:?}", w.slot(SHELL).unwrap().view());
        assert!(view.contains(&format!("asked for {width}")), "{view}");
    };
    window(300);
    let mut w = open(&dir);
    asked(&w, "none");
    w.set_host("show", Data::from("window-1"));
    // In the render that first shows it.
    asked(&w, "300");
    assert!(!loaded(&w, "window-1"), "only the shown copy runs");
    window(400);
    w.reload();
    asked(&w, "400");
    // Kept once another shows, for lists of them and to lay it out at once
    // when it is back, until its file changes.
    w.set_host("show", Data::from("window-2"));
    w.reload();
    asked(&w, "400");
    window(500);
    w.reload();
    asked(&w, "none");
}

/// A shell that writes down each kind of tab the window offers.
const OFFERS: &str = r#"return mod {
    view = function(_, app)
        local offers = {}
        for _, kind in app.kinds do
            table.insert(offers, `{kind.kind} {kind.title} {kind.icon}`)
        end
        return ui.text(table.concat(offers, ", "))
    end,
}"#;

fn offered(w: &Workspace) -> String {
    match w.slot(SHELL).and_then(crate::Slot::view) {
        Some(Node::Text(offers)) => offers.text.to_string(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_tabs_of_waiting_mods_are_read_without_starting_them() {
    let dir = setup();
    let offer = |name: &str, title: &str| {
        let tab = format!("return mod {{ tab = {{ title = '{title}', icon = 'rocket' }},");
        let path = format!("mods/{name}/main.luau");
        write(dir.path(), &path, &WINDOW.replace("return mod {", &tab));
    };
    write(dir.path(), "main.luau", OFFERS);
    offer("window-1", "Factory");
    write(dir.path(), "mods/window-3/main.luau", "not valid Luau");
    let mut w = open(&dir);
    w.take_outbox();
    assert!(offered(&w).is_empty() && w.tabs_unread());
    let job = w.tabs_job().unwrap();
    assert!(!w.tabs_unread() && w.tabs_job().is_none(), "one at a time");
    assert!(w.show_tabs(job.run()));
    assert_eq!(offered(&w), "mod:window-1 Factory rocket");
    assert!(!loaded(&w, "window-1") && w.take_outbox().is_empty());
    assert!(w.problems().is_empty(), "{:?}", w.problems());
    // Nothing is read twice, the broken one and those without a tab included.
    w.reload();
    assert!(!w.tabs_unread() && w.tabs_job().is_none());
    assert_eq!(offered(&w), "mod:window-1 Factory rocket");
    // One that changed while it was read is read again.
    offer("window-2", "Office");
    w.reload();
    let job = w.tabs_job().unwrap();
    offer("window-2", "Bakery");
    w.reload();
    assert!(!w.show_tabs(job.run()), "what was read is old");
    let job = w.tabs_job().unwrap();
    assert!(w.show_tabs(job.run()));
    assert_eq!(
        offered(&w),
        "mod:window-2 Bakery rocket, mod:window-1 Factory rocket"
    );
}

#[test]
fn a_waiting_tab_follows_the_words_and_components_it_uses() {
    let dir = setup();
    write(dir.path(), "main.luau", OFFERS);
    let component = |icon: &str| {
        let text = format!("return component {{ build = function() return '{icon}' end }}");
        write(dir.path(), "components/badge.luau", &text);
    };
    component("rocket");
    write(dir.path(), "locales/en-US/main.ftl", "title = Factory\n");
    write(dir.path(), "locales/fr/main.ftl", "title = Usine\n");
    let tab = "local badge = use 'badge'
        return mod { tab = { title = ui.t('title'), icon = badge() },";
    let window = WINDOW.replace("return mod {", tab);
    write(dir.path(), "mods/window-1/main.luau", &window);
    let mut w = open(&dir);
    w.set_languages(&["en-US"]);
    let job = w.tabs_job().unwrap();
    // Changed while it was read: read again.
    w.set_languages(&["fr"]);
    assert!(!w.show_tabs(job.run()), "what was read is old");
    let read = |w: &mut Workspace| {
        let job = w.tabs_job().unwrap();
        w.show_tabs(job.run())
    };
    assert!(read(&mut w));
    assert_eq!(offered(&w), "mod:window-1 Usine rocket");
    // A reload that changes nothing reads nothing.
    w.reload();
    assert!(!w.tabs_unread());
    // It stays as it was until it is read again.
    w.set_languages(&["en-US"]);
    assert_eq!(offered(&w), "mod:window-1 Usine rocket");
    assert!(read(&mut w));
    assert_eq!(offered(&w), "mod:window-1 Factory rocket");
    write(dir.path(), "locales/en-US/main.ftl", "title = Plant\n");
    component("star");
    w.reload();
    assert!(read(&mut w));
    assert_eq!(offered(&w), "mod:window-1 Plant star");
    // One that is shown says so in that very render.
    w.set_languages(&["fr"]);
    assert_eq!(offered(&w), "mod:window-1 Plant star");
    write(
        dir.path(),
        "main.luau",
        &OFFERS.replace(
            "return ui.text(table.concat(offers, \", \"))",
            "return ui.column { ui.text(table.concat(offers, \", \")), ui.mount { 'window-1', id = 'shown' } }",
        ),
    );
    w.reload();
    let view = format!("{:?}", w.slot(SHELL).unwrap().view());
    assert!(view.contains("Usine star"), "{view}");
    assert!(!loaded(&w, "window-1") && w.problems().is_empty());
}
