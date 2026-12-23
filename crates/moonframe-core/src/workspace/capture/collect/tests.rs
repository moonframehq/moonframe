use {
    crate::{
        ActionPermission, ActionScope, CaptureError, CaptureGrant, ComponentCapture, Data,
        ListSource, ListWindow, Roots, SharedList, WindowState, Workspace, entries::Entry,
        module::Reads, workspace::capture::collect::MAX_BYTES,
    },
    std::{
        collections::BTreeMap,
        fs,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    },
    tempfile::TempDir,
};

fn app(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, source) in files {
        let file = dir.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, source).unwrap();
    }
    dir
}

fn revision(ws: &Workspace, owner: &str) -> String {
    ws.view_actions(owner, ActionScope {
        namespace: None,
        permission: ActionPermission::Read,
    })
    .unwrap()
    .revision
}

fn capture(ws: &Workspace, owner: &str, inputs: &[&str]) -> Result<ComponentCapture, CaptureError> {
    let grant = CaptureGrant { owner, inputs };
    let token = ws.component_revision(owner, grant)?;
    ws.capture_component(owner, &token, grant)
}

#[test]
fn only_granted_reads_from_the_live_draw_survive_without_files_or_redraws() {
    let source = r#"return mod {
        init = function() return { count = 0 }, { { to = "provider:test", msg = "init" } } end,
        update = function(s) s.count += 1 end,
        view = function(s, app)
            return ui.text(tostring(app.dark) .. tostring(app.files) .. tostring(app.absent) .. s.count)
        end,
    }"#;
    let dir = app(&[("main.luau", source)]);
    let mut ws = Workspace::open(dir.path(), false);
    dir.close().unwrap();
    let unused = Arc::new(Sequence::default());
    ws.set_host("unused", virtual_data(unused.clone()));
    ws.set_host("files", Data::from("version one"));
    ws.set_host("dark", Data::from("shadowed"));
    ws.send("shell", "shell", Data::Nil);
    let before = ws.views_run();
    let old = revision(&ws, "shell");
    let grant = CaptureGrant {
        owner: "shell",
        inputs: &["files", "absent", "unused"],
    };
    assert_eq!(
        capture(&ws, "shell", &["files"]).err(),
        Some(CaptureError::Denied)
    );
    assert_eq!(
        capture(&ws, "shell", &["*", "absent"]).err(),
        Some(CaptureError::Denied)
    );
    assert_eq!(ws.component_revision("shell", grant).unwrap(), old);
    let cap = ws.capture_component("shell", &old, grant).unwrap();
    assert_eq!(cap.source.as_deref(), Some(source));
    assert_eq!(cap.props, Data::Nil);
    assert_eq!(cap.state.get("count").and_then(Data::as_i64), Some(1));
    assert_eq!(
        cap.reads,
        Reads::Keys(["absent", "files", "dark"].map(String::from).into())
    );
    assert_eq!(cap.app.keys().collect::<Vec<_>>(), ["dark", "files"]);
    assert_eq!(cap.app["dark"].as_ref(), &Data::Bool(false));
    assert_eq!(ws.views_run(), before);
    assert_eq!(revision(&ws, "shell"), old);
    assert_eq!(ws.take_outbox(), [(
        "test".into(),
        "shell".into(),
        Data::from("init")
    )]);
    assert!(ws.take_requests().is_empty());
    ws.set_host("files", Data::from("version two"));
    assert_eq!(
        ws.capture_component("shell", &old, grant).err(),
        Some(CaptureError::Stale)
    );
    assert_eq!(cap.app["files"].as_str(), Some("version one"));
    drop(ws);
    assert_eq!(Arc::strong_count(&unused), 1);
    assert_eq!(unused.0.load(Ordering::Relaxed), 0);
    assert!(cap.replay().unwrap().matches);
}

#[test]
fn mounted_owner_keeps_its_own_state_props_list_rows_and_window() {
    let dir = app(&[
        (
            "main.luau",
            r#"return mod { view = function() return ui.column {
            ui.mount { "rows", id = "a", props = { name = "first" } },
            ui.mount { "rows", id = "b", props = { name = "second" } },
        } end }"#,
        ),
        (
            "mods/rows/main.luau",
            r#"return mod {
            init = function() return { n = 0 } end,
            update = function(s) s.n += 1 end,
            view = function(s, app, props)
                return ui.list { id = "items", count = 200, row_height = 24,
                    row = function(i)
                        return ui.text((props and props.name or "") .. i .. s.n .. tostring(app.window.width))
                    end }
            end,
        }"#,
        ),
    ]);
    let mut ws = Workspace::open(dir.path(), false);
    let owner = "rows#b";
    let own = WindowState {
        size: Some((241, 300)),
        ..Default::default()
    };
    ws.set_mod_window(owner, Some(own));
    ws.send(owner, owner, Data::from("next"));
    let old = revision(&ws, owner);
    let rows = ListWindow { start: 70, len: 3 };
    assert!(ws.set_list_window(owner, "items", rows));
    let grant = CaptureGrant { owner, inputs: &[] };
    assert_eq!(
        ws.capture_component(owner, &old, grant).err(),
        Some(CaptureError::Stale)
    );
    for other in ["rows", "rows#a", "missing"] {
        assert_eq!(
            ws.capture_component(other, &old, grant).err(),
            Some(CaptureError::Denied)
        );
    }
    let cap = capture(&ws, owner, &[]).unwrap();
    assert!(cap.component.is_none() && cap.source.is_some());
    assert_eq!(cap.props.get("name").and_then(Data::as_str), Some("second"));
    assert_eq!(cap.state.get("n").and_then(Data::as_i64), Some(1));
    assert_eq!(cap.app["window"].as_ref(), &own.data());
    assert!(cap.replay().unwrap().matches);
    assert_eq!(cap.lists["items"], rows);
    assert_eq!(Some(cap.expected.as_ref()), ws.slot(owner).unwrap().view());
    assert_eq!(
        capture(&ws, "rows#a", &[])
            .unwrap()
            .state
            .get("n")
            .and_then(Data::as_i64),
        Some(0)
    );
}

#[test]
fn stateful_component_keeps_entry_library_and_inherited_window() {
    let dir = app(&[
        (
            "main.luau",
            r#"return mod { view = function() return ui.text "shell" end }"#,
        ),
        (
            "mini/main.luau",
            r#"local cell = use "cell"
            return mod { view = function() return cell { id = "left", title = "Inbox" } end }"#,
        ),
        (
            "mini/components/cell.luau",
            r#"return component {
            init = function() return { picked = false } end,
            update = function(s) s.picked = true end,
            build = function(p, s, app)
                return ui.text(p.title .. tostring(s.picked) .. tostring(app.window.active))
            end,
        }"#,
        ),
    ]);
    let mut roots = Roots::from(dir.path());
    let entry = Entry {
        name: "demoapp:mini".into(),
        namespace: "demoapp".into(),
        path: dir.path().join("mini"),
        root: dir.path().to_owned(),
        policy: Default::default(),
        sent: Default::default(),
    };
    let path = entry.path.join("components/cell.luau");
    roots.set_entries(BTreeMap::from([(entry.name.clone(), entry)]));
    let mut ws = Workspace::open(roots, false);
    let own = WindowState {
        active: false,
        ..Default::default()
    };
    ws.set_mod_window("demoapp:mini", Some(own));
    let owner = "demoapp:mini/cell#left";
    ws.send(owner, owner, Data::from("pick"));
    dir.close().unwrap();
    let cap = capture(&ws, owner, &[]).unwrap();
    assert_eq!(cap.component.as_deref(), Some("cell"));
    assert!(cap.source.is_none());
    assert_eq!(cap.library.path("cell"), Some(path));
    assert_eq!(cap.props.get("title").and_then(Data::as_str), Some("Inbox"));
    assert_eq!(cap.state.get("picked"), Some(&Data::Bool(true)));
    assert_eq!(cap.app["window"].as_ref(), &own.data());
    assert!(cap.replay().unwrap().matches);
}

#[derive(Debug, Default)]
struct Sequence(AtomicUsize);

impl ListSource for Sequence {
    fn len(&self) -> usize {
        100
    }

    fn revision(&self) -> u64 {
        1
    }

    fn get(&self, index: usize) -> Option<Data> {
        self.0.fetch_add(1, Ordering::Relaxed);
        (index < self.len()).then_some(Data::Integer(index as i64))
    }
}

fn virtual_data(source: Arc<Sequence>) -> Data {
    Data::map([("rows", Data::VirtualList(SharedList::new(source)))])
}

#[test]
fn sleeping_owner_rejects_unrendered_input_and_state_changes() {
    let dir = app(&[
        (
            "main.luau",
            r#"return mod {
            init = function() return { shown = true } end,
            update = function(s) s.shown = not s.shown end,
            view = function(s) return ui.hsplit {
                ui.pane { ui.text "main" },
                ui.pane { lazy = true, visible = s.shown, ui.mount { "page", id = "lazy" } },
            } end,
        }"#,
        ),
        (
            "mods/page/main.luau",
            r#"return mod {
            init = function() return { count = 0 } end,
            update = function(s) s.count += 1 end,
            view = function(s, app) return ui.text(tostring(app.feed) .. s.count) end,
        }"#,
        ),
    ]);
    let mut ws = Workspace::open(dir.path(), false);
    let owner = "page#lazy";
    let grant = CaptureGrant {
        owner,
        inputs: &["feed"],
    };
    for change_input in [true, false] {
        let before = revision(&ws, owner);
        assert!(ws.capture_component(owner, &before, grant).is_ok());
        ws.send("shell", "shell", Data::Nil);
        if change_input {
            ws.set_host("feed", Data::from("new"));
        } else {
            ws.send("shell", owner, Data::Nil);
        }
        assert_eq!(before, revision(&ws, owner));
        assert_eq!(
            ws.component_revision(owner, grant),
            Err(CaptureError::Stale)
        );
        assert_eq!(
            ws.capture_component(owner, &before, grant).err(),
            Some(CaptureError::Stale)
        );
        ws.send("shell", "shell", Data::Nil);
    }
}

#[test]
fn denied_or_unrepresentable_input_never_becomes_a_partial_capture() {
    let dir = app(&[(
        "main.luau",
        r#"return mod {
        view = function(_, app)
            local input = app.feed
            return ui.text(tostring(input ~= nil))
        end,
    }"#,
    )]);
    let mut ws = Workspace::open(dir.path(), false);
    let rows = Arc::new(Sequence::default());
    ws.set_host("feed", virtual_data(rows.clone()));
    assert_eq!(capture(&ws, "shell", &[]).err(), Some(CaptureError::Denied));
    assert_eq!(
        capture(&ws, "shell", &["feed"]).err(),
        Some(CaptureError::Unsupported)
    );
    assert_eq!(rows.0.load(Ordering::Relaxed), 0);
    ws.set_host("feed", Data::from("x".repeat(MAX_BYTES)));
    assert_eq!(
        capture(&ws, "shell", &["feed"]).err(),
        Some(CaptureError::Limit)
    );
    ws.clear_host("feed", Some(crate::Error::new("private provider details")));
    assert_eq!(
        capture(&ws, "shell", &["feed"]).err(),
        Some(CaptureError::Broken)
    );
}

#[test]
fn rejects_broad_reads_private_builtins_unsupported_state_and_broken_owners() {
    let dir = app(&[
        (
            "main.luau",
            r#"return mod { view = function() return ui.text "ok" end }"#,
        ),
        (
            "mods/all/main.luau",
            r#"return mod { view = function(_, app)
            for _ in app do break end
            return ui.text "ok"
        end }"#,
        ),
        (
            "mods/private/main.luau",
            r#"return mod { view = function(_, app)
            return ui.text(tostring(#app.kinds))
        end }"#,
        ),
        (
            "mods/bad/main.luau",
            r#"return mod {
            init = function() return { secret = function() end } end,
            view = function() return ui.text "ok" end,
        }"#,
        ),
        (
            "mods/error/main.luau",
            r#"return mod { view = function() error("private failure") end }"#,
        ),
        (
            "mods/child/main.luau",
            r#"return mod { view = function() return ui.column { 12 } end }"#,
        ),
    ]);
    let ws = Workspace::open(dir.path(), false);
    assert_eq!(
        capture(&ws, "all", &[]).err(),
        Some(CaptureError::Unsupported)
    );
    assert_eq!(
        capture(&ws, "private", &[]).err(),
        Some(CaptureError::Denied)
    );
    assert!(capture(&ws, "private", &["kinds"]).is_ok());
    assert_eq!(
        capture(&ws, "bad", &[]).err(),
        Some(CaptureError::Unsupported)
    );
    for (owner, expected) in [
        ("error", CaptureError::Broken),
        ("child", CaptureError::Broken),
        ("gone", CaptureError::Missing),
    ] {
        let result = ws.capture_component(owner, "", CaptureGrant { owner, inputs: &[] });
        assert_eq!(result.err(), Some(expected));
    }
}

#[test]
fn repeated_payloads_are_bounded_before_cloning_the_checked_tree() {
    let dir = app(&[(
        "main.luau",
        r#"return mod { view = function()
        local body = string.rep("x", 16000)
        return ui.list { id = "big", count = 400, row_height = 18,
            row = function() return ui.text(body) end }
    end }"#,
    )]);
    let mut ws = Workspace::open(dir.path(), false);
    assert!(capture(&ws, "shell", &[]).is_ok());
    assert!(ws.set_list_window("shell", "big", ListWindow { start: 0, len: 400 }));
    assert_eq!(capture(&ws, "shell", &[]).err(), Some(CaptureError::Limit));
}

#[test]
fn old_revision_cannot_follow_a_remount_and_mutated_props_are_rejected() {
    let dir = app(&[
        (
            "main.luau",
            r#"return mod {
            init = function() return { visible = true } end,
            update = function(s) s.visible = not s.visible end,
            view = function(s)
                if not s.visible then return ui.text "hidden" end
                return ui.mount { "pane", id = "one", props = { title = "first" } }
            end,
        }"#,
        ),
        (
            "mods/pane/main.luau",
            r#"return mod {
            update = function(_, _, props) props.title = "second" end,
            view = function(_, _, props) return ui.text(props and props.title or "") end,
        }"#,
        ),
    ]);
    let mut ws = Workspace::open(dir.path(), false);
    let owner = "pane#one";
    let grant = CaptureGrant { owner, inputs: &[] };
    let first = ws.component_revision(owner, grant).unwrap();
    let saved = ws.capture_component(owner, &first, grant).unwrap();
    assert_eq!(saved.check_owner(&ws, grant), Ok(()));
    ws.send("shell", "shell", Data::Nil);
    assert_eq!(saved.check_owner(&ws, grant), Err(CaptureError::Missing));
    assert_eq!(
        ws.component_revision(owner, grant),
        Err(CaptureError::Missing)
    );
    ws.send("shell", "shell", Data::Nil);
    assert_eq!(saved.check_owner(&ws, grant), Err(CaptureError::Stale));
    assert_eq!(
        ws.capture_component(owner, &first, grant).err(),
        Some(CaptureError::Stale)
    );
    assert!(capture(&ws, owner, &[]).is_ok());
    ws.send(owner, owner, Data::Nil);
    assert_eq!(capture(&ws, owner, &[]).err(), Some(CaptureError::Stale));
}

mod scale;
