use {
    crate::{
        ActionPermission, ActionScope, CaptureError, CaptureGrant, ComponentCapture, Data,
        ListWindow, Node, SHELL, Workspace,
    },
    std::{fs, sync::Arc},
};

fn capture(ws: &Workspace, owner: &str, inputs: &[&str]) -> ComponentCapture {
    let scope = ActionScope {
        namespace: None,
        permission: ActionPermission::Read,
    };
    let revision = ws.view_actions(owner, scope).unwrap().revision;
    ws.capture_component(owner, &revision, CaptureGrant { owner, inputs })
        .unwrap()
}

fn shell(source: &str) -> ComponentCapture {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.luau"), source).unwrap();
    let ws = Workspace::open(dir.path(), false);
    capture(&ws, SHELL, &[])
}

#[test]
fn fresh_vm_uses_loaded_text_and_exact_state_without_init() {
    let source = r#"
        return mod {
            init = function(previous)
                assert(previous == nil)
                return { count = 1 }
            end,
            update = function(state) state.count += 1 end,
            view = function(state, app, props)
                assert(props == nil)
                return ui.text(tostring(state.count))
            end,
        }
    "#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.luau");
    fs::write(&path, source).unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    ws.send(SHELL, SHELL, Data::Nil);
    fs::write(path, "invalid replacement").unwrap();
    let mut cap = capture(&ws, SHELL, &[]);
    assert_eq!(cap.source.as_deref(), Some(source));
    drop(ws);
    dir.close().unwrap();
    for _ in 0..2 {
        let replay = cap.replay().unwrap();
        assert!(replay.matches);
        assert!(matches!(replay.view, Node::Text(text) if text.text == "2"));
    }

    cap.state = Data::map([("count", Data::Integer(7))]);
    let changed = cap.replay().unwrap();
    assert!(!changed.matches);
    assert!(matches!(changed.view, Node::Text(text) if text.text == "7"));
}

#[test]
fn stateful_component_rebuilds_scrolled_rows_from_in_memory_library_and_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let components = dir.path().join("components");
    fs::create_dir(&components).unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"local feed = use "feed"
        return mod { view = function() return feed { id = "one", prefix = "row" } end }"#,
    )
    .unwrap();
    fs::write(
        components.join("label.luau"),
        r#"return component { build = function(props) return ui.text(props.value) end }"#,
    )
    .unwrap();
    fs::write(
        components.join("feed.luau"),
        r#"local label = use "label"
        return component {
            init = function(previous) assert(previous == nil) return "start" end,
            update = function(_, msg) return msg end,
            build = function(props, state, app)
                if state == "oversized" then
                    local large = string.rep("x", 9 * 1024 * 1024)
                    return ui.text(tostring(#large))
                end
                return ui.list {
                    id = "rows", count = 500, row_height = 20,
                    row = function(i)
                        return label { value = `{props.prefix}{i}:{state}:{app.detail}` }
                    end,
                }
            end,
        }"#,
    )
    .unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    let owner = format!("{SHELL}/feed#one");
    ws.send(&owner, &owner, Data::from("picked"));
    ws.set_host("detail", Data::from("old"));
    assert!(ws.set_list_window(&owner, "rows", ListWindow { start: 150, len: 3 }));
    let mut cap = capture(&ws, &owner, &["detail"]);
    assert!(cap.source.is_none());
    ws.set_host("detail", Data::from("new"));
    drop(ws);
    dir.close().unwrap();

    let replay = cap.replay().unwrap();
    assert!(replay.matches);
    let Node::List(list) = replay.view else {
        panic!("expected list")
    };
    assert_eq!(list.start, 150);
    assert_eq!(list.rows.len(), 3);
    assert!(matches!(list.rows.first(), Some(Node::Text(row)) if row.text == "row151:picked:old"));
    cap.lists.clear();
    assert!(!cap.replay().unwrap().matches);

    // A 9 MiB string would fit a mod's VM, but exceeds a component's 8 MiB.
    cap.state = Data::from("oversized");
    assert!(matches!(cap.replay(), Err(CaptureError::Replay)));
}

#[test]
fn same_label_with_different_message_or_reads_is_a_mismatch() {
    let source = r#"return mod { view = function(state, app, props)
        assert(state == nil and props == nil)
        return ui.button { "Pick", msg = "first" }
    end }"#;
    let mut cap = shell(source);
    assert!(cap.replay().unwrap().matches);
    cap.source = Some(source.replace("first", "second").into());
    let changed = cap.replay().unwrap();
    assert_ne!(changed.view, *cap.expected);
    assert!(!changed.matches);
    cap.source = Some(
        source
            .replace(
                "return ui.button",
                "local _ = app.missing; return ui.button",
            )
            .into(),
    );
    let changed = cap.replay().unwrap();
    assert_eq!(changed.view, *cap.expected);
    assert!(!changed.matches);
}

#[test]
fn replay_cannot_recover_live_upvalues() {
    let cap = shell(
        r#"
        local label = "fresh"
        return mod {
            init = function() label = "live" return {} end,
            view = function(state)
                assert(type(state) == "table" and next(state) == nil)
                return ui.text(label)
            end,
        }
    "#,
    );
    let replay = cap.replay().unwrap();
    assert!(!replay.matches);
    assert!(matches!(replay.view, Node::Text(text) if text.text == "fresh"));
}

#[test]
fn invalid_code_errors_broken_children_and_runaway_views_fail_closed() {
    let mut cap = shell("return mod { view = function() return ui.text('ok') end }");
    for source in [
        "bad source",
        "error('private')",
        "return mod { view = function() error('private') end }",
        "return mod { view = function() return ui.column { {type='unknown'} } end }",
        "return mod { view = function() while true do end end }",
    ] {
        cap.source = Some(Arc::from(source));
        assert!(
            matches!(cap.replay(), Err(CaptureError::Replay)),
            "{source}"
        );
    }
}

#[test]
fn replay_sandboxes_top_level_and_view_and_skips_init() {
    let mut cap = shell("return mod { view = function() return ui.spacer() end }");
    cap.source = Some(Arc::from(
        r#"
        assert(print == nil and warn == nil and require == nil and loadstring == nil)
        log('replay top level')
        return mod {
            init = function() error('init must never run') end,
            view = function()
                assert(io == nil and os == nil)
                log('replay view')
                return ui.spacer()
            end,
        }
    "#,
    ));
    assert!(cap.replay().unwrap().matches);
}

#[test]
fn candidate_cannot_cross_owners_or_widen_the_input_set() {
    let live = shell("return mod { view = function() return ui.text('live') end }");
    let mut candidate = shell("return mod { view = function() return ui.text('candidate') end }");
    assert!(live.matches_candidate(&candidate).unwrap());
    candidate.owner = "sibling".into();
    assert_eq!(
        live.matches_candidate(&candidate),
        Err(CaptureError::Denied)
    );
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        "return mod { view = function(_,app) return ui.text(app.extra or 'missing') end }",
    )
    .unwrap();
    let ws = Workspace::open(dir.path(), false);
    let extra = capture(&ws, SHELL, &["extra"]);
    assert_eq!(
        live.matches_candidate(&extra),
        Err(CaptureError::Unsupported)
    );
}
