use {
    super::*,
    crate::entries::{Entries, RootPolicy},
};

const LAZY: &str = r#"
return mod {
    init = function(previous) return previous or { n = 0 }, { { to = "provider:started", msg = true } } end,
    update = function(state, msg) if msg == "add" then state.n += 1 end end,
    view = function(state, app) return ui.text((app.rows or "none") .. tostring(state.n)) end,
}"#;

fn setup() -> (tempfile::TempDir, Entries) {
    let dir = app(&[]);
    write(
        dir.path(),
        "main.luau",
        r#"return mod {
        view = function(_, app)
            if app.show then return ui.mount "pages:outer" end
            return ui.text "home"
        end,
    }"#,
    );
    let entries = Entries::default();
    entries
        .add_root("pages", dir.path(), RootPolicy::default())
        .unwrap();
    entries.set_on_mount(["pages:inner".into(), "pages:outer".into()]);
    for (name, source) in [
        (
            "outer",
            "return mod { view = function() return ui.mount 'pages:inner' end }",
        ),
        ("inner", LAZY),
    ] {
        write(dir.path(), &format!("{name}/main.luau"), source);
        entries
            .add_entry("pages", name, dir.path().join(name))
            .unwrap();
    }
    (dir, entries)
}

#[test]
fn dormant_entries_start_once_on_nested_mount_and_read_current_data() {
    let (dir, entries) = setup();
    let mut w = Workspace::open_for_window(
        entries.apply(dir.path().into()),
        false,
        None,
        Default::default(),
    );
    assert!(w.take_outbox().is_empty());
    assert!(!w.wanted_providers().unwrap().contains("rows"));
    w.set_host("rows", Data::from("latest"));
    assert!(w.slot("pages:inner").unwrap().view().is_none());
    w.set_host("show", Data::Bool(true));
    assert!(w.wanted_providers().unwrap().contains("rows"));
    assert_eq!(w.take_outbox().len(), 1);
    assert!(
        matches!(w.slot("pages:inner").unwrap().view(), Some(Node::Text(t)) if t.text == "latest0")
    );
    w.set_host("show", Data::Bool(false));
    w.set_host("show", Data::Bool(true));
    assert!(w.take_outbox().is_empty());
}

#[test]
fn direct_message_loads_a_dormant_entry_before_delivery() {
    let (dir, entries) = setup();
    let mut w = Workspace::open_for_window(
        entries.apply(dir.path().into()),
        false,
        None,
        Default::default(),
    );
    w.send("shell", "pages:inner", Data::from("add"));
    assert!(
        matches!(w.slot("pages:inner").unwrap().view(), Some(Node::Text(t)) if t.text == "none1")
    );
    assert!(w.problems().is_empty());
}

#[test]
fn first_message_sees_retained_topics_and_current_providers_once() {
    let (dir, entries) = setup();
    write(
        dir.path(),
        "inner/main.luau",
        r#"return mod {
            subscribe = { "selection", "provider/rows" },
            init = function() return { seen = "" } end,
            update = function(state, msg)
                if msg == "open" then
                    return state, { { to = "provider:opened", msg = state.seen } }
                end
                state.seen ..= msg.value
            end,
            view = function(state) return ui.text(state.seen) end,
        }"#,
    );
    let mut w = Workspace::open_for_window(
        entries.apply(dir.path().into()),
        false,
        None,
        Default::default(),
    );
    w.send(SHELL, "topic:selection", Data::from("picked"));
    w.set_host("rows", Data::from("old"));
    w.set_host("rows", Data::from("latest"));
    assert!(w.slot("pages:inner").unwrap().view().is_none());
    w.send(SHELL, "pages:inner", Data::from("open"));
    assert_eq!(w.take_outbox(), vec![(
        "opened".into(),
        "pages:inner".into(),
        Data::from("pickedlatest")
    )]);
    assert!(
        matches!(w.slot("pages:inner").unwrap().view(), Some(Node::Text(t)) if t.text == "pickedlatest")
    );
}

#[test]
fn first_window_reads_deferred_metadata_without_a_message() {
    let (dir, entries) = setup();
    write(
        dir.path(),
        "inner/main.luau",
        r#"return mod {
            title = "Details",
            window = { size = { width = 720, height = 480 }, titlebar = "hidden" },
            view = function() return ui.text "ready" end,
        }"#,
    );
    let mut w = Workspace::open_for_window(
        entries.apply(dir.path().into()),
        false,
        None,
        Default::default(),
    );
    assert!(w.slot("pages:inner").unwrap().meta().is_none());
    let meta = w.prepare_mod_window("pages:inner").unwrap().meta().unwrap();
    assert_eq!(meta.title.as_deref(), Some("Details"));
    assert_eq!(meta.window.unwrap().size, Some((720., 480.)));
}

#[test]
fn opening_a_window_after_a_dormant_session_keeps_saved_state() {
    let (dir, entries) = setup();
    let saved = Memory::default();
    let open = || {
        Workspace::open_for_window(
            entries.apply(dir.path().into()),
            false,
            Some(Box::new(saved.clone())),
            Default::default(),
        )
    };
    open().send(SHELL, "pages:inner", Data::from("add"));
    let mut idle = open();
    idle.set_host("rows", Data::from("unused"));
    assert!(idle.take_outbox().is_empty());
    drop(idle);
    let mut restored = open();
    restored.set_mod_window("pages:inner", Some(crate::WindowState::default()));
    assert!(
        matches!(restored.slot("pages:inner").unwrap().view(), Some(Node::Text(t)) if t.text == "none1")
    );
}

#[test]
fn keyed_mounts_do_not_start_the_singleton() {
    let (dir, entries) = setup();
    write(
        dir.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount { "pages:inner", id = "copy" } end }"#,
    );
    let mut w = Workspace::open_for_window(
        entries.apply(dir.path().into()),
        false,
        None,
        Default::default(),
    );
    assert!(w.slot("pages:inner").unwrap().view().is_none());
    assert!(w.slot("pages:inner#copy").unwrap().view().is_some());
    assert_eq!(w.take_outbox().len(), 1);
}

#[test]
fn reload_replaces_pending_source_and_checks_are_eager() {
    let (dir, entries) = setup();
    let mut w = Workspace::open_for_window(
        entries.apply(dir.path().into()),
        false,
        None,
        Default::default(),
    );
    write(dir.path(), "inner/main.luau", "not valid Luau");
    w.reload();
    assert!(w.slot("pages:inner").unwrap().error().is_none());
    w.set_host("show", Data::Bool(true));
    assert!(w.slot("pages:inner").unwrap().error().is_some());
    let checked = Workspace::open(entries.apply(dir.path().into()), false);
    assert!(checked.slot("pages:inner").unwrap().error().is_some());
}
