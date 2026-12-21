use {
    super::{Action, Data, Scene, Value, Workspace, json},
    moonframe_core::SHELL,
    std::{
        fs, io,
        sync::atomic::{AtomicUsize, Ordering},
    },
};

fn app(children: &str) -> io::Result<Workspace> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().canonicalize()?.join(format!(
        "meridian-scene-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let source = r#"
        return mod {
            init = function() return { removed = false } end,
            update = function(s, msg) s.removed = msg.action == "clear" end,
            view = function(s)
                return ui.panel { title = "Controls", CHILDREN }
            end,
        }
    "#;
    fs::create_dir(&root)?;
    fs::write(root.join("main.luau"), source.replace("CHILDREN", children))?;
    let app = Workspace::open(root.as_path(), true);
    fs::remove_dir_all(root)?;
    Ok(app)
}

fn reply(scene: &Scene, accepted: bool) -> io::Result<Value> {
    let mut bytes = Vec::new();
    scene.reply(&mut bytes, accepted)?;
    Ok(serde_json::from_slice(&bytes)?)
}

const CONTROLS: &str = r#"
    ui.input { id = "task", value = "Draft", change = "edit", submit = "add" },
    ui.button { "Create", msg = { action = "add" } },
    ui.button { "Remove", msg = { action = "clear" } },
    not s.removed and ui.button {
        "First", class = "check", msg = { action = "toggle:1", done = true, id = "row-1" },
    },
    ui.button {
        "Second", class = "check",
        msg = { action = s.removed and "toggle:1" or "toggle:2", done = false, id = "row-2" },
    },
"#;

fn local(msg: Data) -> Option<Action> {
    Some(Action::Send { to: None, msg })
}

#[test]
fn checkbox_keeps_identity_and_rebinds_the_private_action() -> io::Result<()> {
    let mut app = app(CONTROLS)?;
    let scene = Scene::project(&app, 0).ok_or(io::ErrorKind::InvalidData)?;
    let frame = reply(&scene, true)?;
    assert!(frame.get("state").is_none());
    assert!(!frame.to_string().contains("toggle:"));
    let nodes = &frame["children"];
    assert_eq!(nodes[3]["checked"], true);
    assert_eq!(
        nodes[4],
        json!({
            "kind":"checkbox","target":"check:row-2","style":"","label":"Second",
            "checked":false,"disabled":false,
        })
    );
    let toggle = |action: &str| {
        local(Data::map([
            ("action", Data::from(action)),
            ("done", Data::Bool(false)),
            ("id", Data::from("row-2")),
        ]))
    };
    assert_eq!(scene.action("check:row-2", None), toggle("toggle:2"));
    assert!(scene.action("toggle:2", None).is_none());
    assert!(scene.action("check:row-2", Some("true")).is_none());
    assert!(scene.submit("check:row-2").is_none());
    let clear = scene
        .action("button/2", None)
        .ok_or(io::ErrorKind::InvalidData)?;
    assert_eq!(
        Some(clear.clone()),
        local(Data::map([("action", "clear".into())]))
    );
    app.dispatch(SHELL, &clear);
    let next = Scene::project(&app, 1).ok_or(io::ErrorKind::InvalidData)?;
    assert_eq!(reply(&next, true)?["children"][3], nodes[4]);
    assert!(next.action("check:row-1", None).is_none());
    assert_eq!(next.action("check:row-2", None), toggle("toggle:1"));
    Ok(())
}

#[test]
fn submit_is_a_distinct_enabled_local_string_route() -> io::Result<()> {
    let app = app(&format!(
        r#"{CONTROLS}
        ui.input {{ id = "plain", value = "", change = "edit" }},
        ui.input {{ id = "locked", value = "", change = "edit", submit = "add", disabled = true }},
        ui.button {{ "Done", class = "check", disabled = true,
            msg = {{ action = "toggle:3", id = "row-3", done = true }} }},
        "#
    ))?;
    let scene = Scene::project(&app, 0).ok_or(io::ErrorKind::InvalidData)?;
    let frame = reply(&scene, true)?;
    assert_eq!(frame["children"][0]["submit"], true);
    assert!(!frame.to_string().contains("add"));
    assert_eq!(scene.submit("input:task"), local("add".into()));
    assert_eq!(
        scene.action("button/1", None),
        local(Data::map([("action", "add".into())]))
    );
    assert_eq!(
        scene.action("input:task", Some("new")),
        local(Data::map([("msg", "edit".into()), ("value", "new".into())]))
    );
    assert!(scene.action("input:task", None).is_none());
    assert!(scene.action("input:locked", Some("new")).is_none());
    assert!(scene.action("check:row-3", None).is_none());
    for target in ["input:plain", "input:locked", "button/1", "add"] {
        assert!(scene.submit(target).is_none());
    }
    Ok(())
}

#[test]
fn state_is_success_only_and_unavailable_disables_every_route() -> io::Result<()> {
    let app = app(CONTROLS)?;
    for (revision, state) in [(0, "restored"), (1, "saved"), (0, "unavailable")] {
        let scene =
            Scene::with_state(&app, revision, Some(state)).ok_or(io::ErrorKind::InvalidData)?;
        let success = reply(&scene, true)?;
        assert_eq!(success["state"], state);
        let rejected = reply(&scene, false)?;
        assert!(rejected.get("state").is_none());
        assert_eq!(rejected["revision"], revision);
        assert_eq!(rejected["children"], success["children"]);
        let enabled = state != "unavailable";
        assert_eq!(scene.submit("input:task").is_some(), enabled);
        assert_eq!(scene.action("input:task", Some("x")).is_some(), enabled);
        assert_eq!(scene.action("button/1", None).is_some(), enabled);
        assert_eq!(scene.action("check:row-1", None).is_some(), enabled);
        let children = success["children"]
            .as_array()
            .ok_or(io::ErrorKind::InvalidData)?;
        for node in children {
            assert_eq!(node["disabled"], !enabled);
        }
    }
    assert!(Scene::with_state(&app, 0, Some("unknown")).is_none());
    Ok(())
}

#[test]
fn reject_malformed_private_messages_and_duplicate_or_invalid_targets() -> io::Result<()> {
    for msg in [
        "'toggle:1'",
        "{ action = 'toggle:1', done = true }",
        "{ action = 'toggle:1', id = 'row' }",
        "{ action = 'toggle:1', id = 'row', done = 1 }",
        "{ action = {}, id = 'row', done = true }",
        "{ action = 'toggle:1', id = 'row', done = true, extra = true }",
        "{ action = 'toggle:1', id = '', done = true }",
        "{ action = 'toggle:1', id = 'a/b', done = true }",
        "{ action = 'toggle:1', id = string.rep('a', 123), done = true }",
    ] {
        let child = format!("ui.button {{ 'X', class = 'check', msg = {msg} }}");
        assert!(Scene::project(&app(&child)?, 0).is_none(), "{child}");
    }
    for child in [
        "ui.button { 'X', msg = { action = '' } }",
        "ui.button { 'X', msg = { action = 'add', extra = 1 } }",
        "ui.button { 'X', msg = { action = 'add' }, to = 'other' }",
        "ui.button { 'X', class = 'check', disabled = true,
            msg = { action = 'toggle:3', id = 'row-1', done = false } }",
        "ui.input { id = 'x', value = '', change = 'edit', submit = { action = 'add' } }",
        "ui.input { id = 'x', value = '', change = 'edit', submit = string.rep('a', 129) }",
    ] {
        let app = app(&format!("{CONTROLS}{child}"))?;
        assert!(Scene::project(&app, 0).is_none(), "{child}");
    }
    Ok(())
}
