// keep-sorted start
mod rows;
mod save;
// keep-sorted end

use {
    crate::{
        ActionError, ActionPermission, ActionScope, Data, ListWindow, SHELL, SemanticAction,
        Workspace,
    },
    std::fs,
};

const OPERATE: ActionScope<'static> = ActionScope {
    namespace: None,
    permission: ActionPermission::Operate,
};

fn shell(source: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.luau"), source).unwrap();
    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

fn pick(id: &str) -> SemanticAction {
    SemanticAction {
        action: "pick".into(),
        id: id.into(),
    }
}

#[test]
fn rejection_never_dispatches_or_discloses_the_control_payload() {
    let (_dir, mut ws) = shell(
        r#"
        return mod {
            init=function() return {secret="state-secret"} end,
            update=function(state) state.changed=true end,
            view=function(state)
                local function button(id, disabled)
                    return ui.button { "label-secret", disabled=disabled, msg="message-secret",
                        semantic={action="pick",id=id} }
                end
                return ui.column {
                    button("once",false), button("twice",false), button("twice",true),
                    button("locked",true),
                    ui.button {"Copy", copy="clipboard-secret", semantic={action="pick",id="copy"}},
                    ui.button {"Send", to="other", msg="remote-secret", semantic={action="pick",id="send"}},
                    ui.input {value=state.secret,change="edit"},
                }
            end
        }
    "#,
    );
    let read = ActionScope {
        permission: ActionPermission::Read,
        ..OPERATE
    };
    let catalog = ws.view_actions(SHELL, read).unwrap();
    let output = format!("{:?}", catalog.data());
    for private in ["secret", "main.luau", "source", "state", "msg", "value"] {
        assert!(!output.contains(private), "{output}");
    }
    let rev = &catalog.revision;
    let locked = ws.query_action(SHELL, read, &pick("locked")).unwrap();
    assert!(locked.item.disabled);
    assert!(!format!("{:?}", locked.data()).contains("secret"));
    assert_eq!(
        ws.query_action(SHELL, read, &pick("twice")),
        Err(ActionError::Ambiguous)
    );
    assert_eq!(
        ws.query_action(SHELL, read, &pick("gone")),
        Err(ActionError::Missing)
    );
    assert_eq!(
        ws.invoke_action(SHELL, read, &pick("once"), rev),
        Err(ActionError::Unauthorized)
    );
    let restricted = ActionScope {
        namespace: Some("mini"),
        ..OPERATE
    };
    assert_eq!(
        ws.query_action(SHELL, restricted, &pick("once")),
        Err(ActionError::Unauthorized)
    );
    assert_eq!(
        ws.subscribe_action(SHELL, restricted, &pick("once"), rev)
            .err(),
        Some(ActionError::Unauthorized)
    );
    let (_, mut watch) = ws
        .subscribe_action(SHELL, read, &pick("once"), rev)
        .unwrap();
    assert_eq!(
        watch.observe(&ws, restricted),
        Err(ActionError::Unauthorized)
    );
    assert_eq!(watch.observe(&ws, read), Err(ActionError::Stale));
    assert!(restricted.reaches("mini:page#2"));
    assert!(!restricted.reaches("minix:page"));
    assert_eq!(
        ws.view_actions(SHELL, restricted),
        Err(ActionError::Unauthorized)
    );
    assert_eq!(
        ws.invoke_action(SHELL, restricted, &pick("once"), rev),
        Err(ActionError::Unauthorized)
    );
    for (id, expected) in [
        ("twice", ActionError::Ambiguous),
        ("locked", ActionError::Disabled),
        ("unknown", ActionError::Missing),
        ("copy", ActionError::Unsupported),
        ("send", ActionError::Unsupported),
    ] {
        assert_eq!(
            ws.invoke_action(SHELL, OPERATE, &pick(id), rev),
            Err(expected)
        );
    }
    assert_eq!(ws.view_actions(SHELL, read).unwrap(), catalog);
    assert_eq!(
        ws.slot(SHELL)
            .unwrap()
            .state()
            .unwrap()
            .unwrap()
            .get("changed"),
        None
    );
}

#[test]
fn same_name_new_lifetime_and_same_target_after_row_refill_are_stale() {
    let (dir, mut ws) = shell(
        r#"return mod {view=function()
        return ui.list {id="rows",count=500,row_height=20,row=function(i)
            return ui.row {msg=i,semantic={action="pick",id=tostring(i)}}
        end}
    end}"#,
    );
    let revision = ws.view_actions(SHELL, OPERATE).unwrap().revision;
    let mut other = Workspace::open(dir.path(), false);
    assert_eq!(
        other.invoke_action(SHELL, OPERATE, &pick("1"), &revision),
        Err(ActionError::Stale)
    );
    let draws = ws.views_run();
    for start in [200, 0] {
        assert!(ws.set_list_window(SHELL, "rows", ListWindow { start, len: 20 }));
    }
    assert_eq!(ws.views_run(), draws);
    assert_eq!(
        ws.invoke_action(SHELL, OPERATE, &pick("1"), &revision),
        Err(ActionError::Stale)
    );
    ws.set_host("unrelated", Data::Bool(true));
    let current = ws.view_actions(SHELL, OPERATE).unwrap();
    assert!(current.actions.iter().any(|item| item.target == pick("1")));
    assert_ne!(current.revision, revision);
}

#[test]
fn discovery_stops_at_mounts_and_remounting_the_same_owner_expires_its_revision() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("mods/page")).unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {view=function(_, app)
        if app.hidden then return ui.text "Hidden" end
        return ui.mount {"page", id="one"}
    end}"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("mods/page/main.luau"),
        r#"return mod {view=function()
        return ui.button {"Go", msg="go", semantic={action="pick", id="same"}}
    end}"#,
    )
    .unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    assert!(ws.view_actions(SHELL, OPERATE).unwrap().actions.is_empty());
    let owner = "page#one";
    let first = ws.view_actions(owner, OPERATE).unwrap();
    assert!(first.actions.iter().any(|item| item.target == pick("same")));
    let subscribe = || {
        ws.subscribe_action(owner, OPERATE, &pick("same"), &first.revision)
            .unwrap()
            .1
    };
    let mut removed = subscribe();
    let mut replaced = subscribe();
    ws.set_host("hidden", Data::Bool(true));
    assert_eq!(removed.observe(&ws, OPERATE), Err(ActionError::Missing));
    assert_eq!(ws.view_actions(owner, OPERATE), Err(ActionError::Missing));
    ws.set_host("hidden", Data::Bool(false));
    assert_eq!(removed.observe(&ws, OPERATE), Err(ActionError::Stale));
    assert_eq!(replaced.observe(&ws, OPERATE), Err(ActionError::Stale));
    assert_eq!(
        ws.subscribe_action(owner, OPERATE, &pick("same"), &first.revision)
            .err(),
        Some(ActionError::Stale)
    );
    assert_eq!(
        ws.view_actions(owner, OPERATE).unwrap().actions,
        first.actions
    );
    assert_eq!(
        ws.invoke_action(owner, OPERATE, &pick("same"), &first.revision),
        Err(ActionError::Stale)
    );
}

#[test]
fn incomplete_discovery_fails_closed() {
    let (_dir, mut ws) = shell(
        r#"return mod {view=function(_, app)
        local nodes = { ui.button {"Go", msg="go", semantic={action="pick", id="same"}} }
        if app.long then
            for _=1,50 do table.insert(nodes, ui.text(string.rep("x", 3500))) end
        end
        return ui.column(nodes)
    end}"#,
    );
    let target = pick("same");
    let initial = ws.query_action(SHELL, OPERATE, &target).unwrap();
    let (_, mut watch) = ws
        .subscribe_action(SHELL, OPERATE, &target, &initial.revision)
        .unwrap();
    ws.set_host("long", Data::Bool(true));
    assert_eq!(ws.view_actions(SHELL, OPERATE), Err(ActionError::Truncated));
    assert_eq!(watch.observe(&ws, OPERATE), Err(ActionError::Truncated));
    ws.set_host("long", Data::Bool(false));
    assert_eq!(watch.observe(&ws, OPERATE), Err(ActionError::Stale));
}

#[test]
fn observation_follows_host_draws_without_scheduling_work_or_repeating_a_snapshot() {
    let (_dir, mut ws) = shell(
        r#"return mod { view=function(_,app)
            return ui.button { app.caption or "secret", msg="secret",
                disabled=app.locked or false, semantic={action="pick",id="one"} }
        end }"#,
    );
    let target = pick("one");
    let query = ws.query_action(SHELL, OPERATE, &target).unwrap();
    let (initial, mut watch) = ws
        .subscribe_action(SHELL, OPERATE, &target, &query.revision)
        .unwrap();
    assert_eq!(initial, query);
    let draws = ws.views_run();
    assert_eq!(watch.observe(&ws, OPERATE), Ok(None));
    assert_eq!(ws.views_run(), draws);

    ws.set_host("caption", Data::from("another secret"));
    assert_ne!(
        ws.query_action(SHELL, OPERATE, &target).unwrap().revision,
        query.revision
    );
    assert_eq!(watch.observe(&ws, OPERATE), Ok(None));
    ws.set_host("locked", Data::Bool(true));
    let draws = ws.views_run();
    let change = watch.observe(&ws, OPERATE).unwrap().unwrap();
    assert!(change.item.disabled);
    assert_eq!(change, &ws.query_action(SHELL, OPERATE, &target).unwrap());
    assert!(!format!("{:?}", change.data()).contains("secret"));
    assert_eq!(watch.observe(&ws, OPERATE), Ok(None));
    assert_eq!(ws.views_run(), draws);

    let read = ActionScope {
        permission: ActionPermission::Read,
        ..OPERATE
    };
    let downgraded = watch.observe(&ws, read).unwrap().unwrap();
    assert_eq!(downgraded.permission, ActionPermission::Read);
    assert_eq!(watch.observe(&ws, read), Ok(None));
    assert_eq!(ws.views_run(), draws);
}

#[test]
fn a_secret_fields_text_is_never_read() {
    let (_dir, ws) = shell(
        r#"
        return mod {
            view=function()
                return ui.column {
                    ui.input {id="user", change="user"},
                    ui.input {id="password", value="given-secret", secret=true, change="password"},
                }
            end
        }
    "#,
    );
    // What the user typed, as the host has it for every field drawn.
    let live = |_: &str, id: &str| Some(format!("typed-{id}"));
    let tree = ws.view_tree(SHELL, &|_| true, &live).unwrap();
    let values: Vec<_> = tree
        .nodes
        .iter()
        .filter_map(|node| node.value.as_deref())
        .collect();
    assert_eq!(values, ["typed-user", "(hidden)"]);
}
