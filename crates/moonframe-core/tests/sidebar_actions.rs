//! Load the shipped Luau and dispatch its actual checked controls without
//! starting a renderer, Git process, activity log or agent.
#![allow(clippy::unwrap_used)]

use {
    moonframe_core::{
        Acting, Action, ActionError, ActionPermission, ActionScope, AppLayer, DEVTOOLS,
        DEVTOOLS_ACTIVITY, Data, Devtools, Request, Roots, SemanticAction, ViewAct, Workspace,
    },
    std::{fs, path::Path},
};

const CHANGES: &str = "changes";
const FIRST: &str = "private-project/secret-first.rs";
const SECOND: &str = "private-project/secret-second.rs";
const OPERATE: ActionScope<'static> = ActionScope {
    namespace: None,
    permission: ActionPermission::Operate,
};
const READ: ActionScope<'static> = ActionScope {
    namespace: None,
    permission: ActionPermission::Read,
};

fn open() -> (tempfile::TempDir, Workspace) {
    open_app(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app"))
}

fn open_app(root: &Path) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod { view = function() return ui.mount "changes" end }"#,
    )
    .unwrap();

    let roots = Roots::bundled(root.to_path_buf(), vec![], AppLayer {
        path: dir.path().into(),
        keep: vec![CHANGES.into()],
    });
    let ws = Workspace::open_for_window(roots, false, None, Default::default());
    healthy(&ws);
    (dir, ws)
}

fn healthy(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn target(action: &str, id: &str) -> SemanticAction {
    SemanticAction {
        action: action.into(),
        id: id.into(),
    }
}

fn message(target: &SemanticAction) -> Data {
    Data::map([
        ("action", target.action.as_str().into()),
        ("id", target.id.as_str().into()),
    ])
}

fn named(ws: &Workspace, owner: &str, action: &str) -> SemanticAction {
    let catalog = ws.view_actions(owner, OPERATE).unwrap();
    let mut matches = catalog
        .actions
        .iter()
        .filter(|item| item.target.action == action);
    let item = matches.next().unwrap();
    assert!(matches.next().is_none(), "duplicate {action}");
    assert!(!item.ambiguous);
    item.target.clone()
}

fn check(
    ws: &Workspace,
    owner: &str,
    target: &SemanticAction,
    label: &str,
    enabled: bool,
) -> String {
    healthy(ws);
    let snapshot = ws.query_action(owner, OPERATE, target).unwrap();
    assert_eq!(snapshot.item.disabled, !enabled);
    assert_eq!(snapshot.item.supported, enabled);
    let tree = ws
        .view_tree(owner, &|name| name == owner, &|_, _| None)
        .unwrap();
    let node = tree
        .nodes
        .iter()
        .find(|node| node.semantic.as_ref() == Some(target))
        .unwrap();
    assert_eq!(node.name, label);
    assert_eq!(node.role, "button");
    assert_eq!(node.disabled, !enabled);
    let click = ws.view_act(
        owner,
        &|name| name == owner,
        &node.reference,
        &ViewAct::Click,
    );
    if enabled {
        assert_eq!(
            click,
            Ok(Acting::Send {
                owner: owner.into(),
                action: Action::Send {
                    to: None,
                    msg: message(target),
                },
            })
        );
    } else {
        assert!(click.is_err());
    }
    let report = ws
        .explain_action(owner, READ, target, &snapshot.revision, None)
        .unwrap();
    let declared = report.get("declared").unwrap().get("action").unwrap();
    assert_eq!(declared.get("enabled"), Some(&Data::Bool(enabled)));
    let reason = if enabled {
        "available"
    } else {
        "unavailable"
    };
    assert_eq!(declared.get("reason"), Some(&Data::from(reason)));
    assert_eq!(
        declared.get("effects"),
        Some(&Data::List(vec!["send".into()]))
    );
    let public = format!(
        "{:?} {:?}",
        snapshot.data(),
        ws.view_actions(owner, READ).unwrap().data()
    );
    for private in ["private-project", "secret-", "private-event", "main.luau"] {
        assert!(!public.contains(private), "{public}");
    }
    snapshot.revision
}

fn git(ws: &mut Workspace, diff: Option<&str>) {
    publish_git(ws, diff, &[FIRST, SECOND]);
}

fn publish_git(ws: &mut Workspace, diff: Option<&str>, paths: &[&str]) {
    let files = paths
        .iter()
        .copied()
        .map(|path| {
            Data::map([
                ("path", path.into()),
                ("status", "M".into()),
                ("added", Data::Integer(1)),
                ("deleted", Data::Integer(0)),
            ])
        })
        .collect();
    let diff = diff.map_or(Data::Nil, |path| {
        Data::map([("path", path.into()), ("hunks", Data::List(vec![]))])
    });
    ws.set_host(
        "git",
        Data::map([
            ("available", true.into()),
            ("repository", true.into()),
            ("root", "/private-project".into()),
            ("changed", Data::Integer(paths.len() as i64)),
            ("added", Data::Integer(2)),
            ("deleted", Data::Integer(0)),
            ("files", Data::List(files)),
            ("diff", diff),
        ]),
    );
    healthy(ws);
}

fn one_git_request(ws: &mut Workspace, expected: Data) {
    assert_eq!(ws.take_outbox(), vec![(
        "git".to_owned(),
        CHANGES.to_owned(),
        expected
    )]);
    assert!(ws.take_requests().is_empty());
    healthy(ws);
}

fn pick(ws: &mut Workspace, path: &str) {
    ws.send(CHANGES, CHANGES, Data::map([("pick", path.into())]));
    one_git_request(ws, Data::map([("diff", path.into())]));
}

fn one_snapshot(ws: &mut Workspace, via: Option<&str>) {
    let requests = ws.take_requests();
    let [
        (
            owner,
            Request::Devtools(Devtools::Activity {
                action,
                data,
                reply,
            }),
        ),
    ] = requests.as_slice()
    else {
        panic!("expected exactly one activity snapshot, got {requests:?}");
    };
    assert_eq!(owner, DEVTOOLS_ACTIVITY);
    assert_eq!(action, "snapshot");
    assert_eq!(
        *data,
        via.map_or(Data::Nil, |via| Data::map([("via", via.into())]))
    );
    assert_eq!(*reply, Data::map([("activity_snapshot", true.into())]));
    assert!(ws.take_outbox().is_empty());
    healthy(ws);
}

#[test]
fn refresh_shares_the_busy_guard_and_rearms_on_equal_publication() {
    let (_dir, mut ws) = open();
    let refresh = target("changes.refresh", "sidebar");
    // Looking again is available during initial loading too.
    check(&ws, CHANGES, &refresh, "Look again", true);
    git(&mut ws, None);
    let before = check(&ws, CHANGES, &refresh, "Look again", true);
    assert_eq!(
        ws.invoke_action(CHANGES, READ, &refresh, &before),
        Err(ActionError::Unauthorized)
    );
    assert!(!ws.has_outgoing());
    ws.invoke_action(CHANGES, OPERATE, &refresh, &before)
        .unwrap();
    one_git_request(&mut ws, Data::map([("refresh", true.into())]));
    let busy = check(&ws, CHANGES, &refresh, "Looking…", false);
    assert_eq!(
        ws.invoke_action(CHANGES, OPERATE, &refresh, &before),
        Err(ActionError::Stale)
    );
    assert_eq!(
        ws.invoke_action(CHANGES, OPERATE, &refresh, &busy),
        Err(ActionError::Disabled)
    );
    ws.send(CHANGES, CHANGES, message(&refresh));
    ws.send(CHANGES, CHANGES, "refresh".into());
    assert!(!ws.has_outgoing());
    git(&mut ws, None);
    check(&ws, CHANGES, &refresh, "Look again", true);
    ws.send(CHANGES, CHANGES, "refresh".into());
    one_git_request(&mut ws, Data::map([("refresh", true.into())]));
}

#[test]
fn retained_diff_for_a_removed_file_does_not_reuse_a_close_target() {
    let (_dir, mut ws) = open();
    git(&mut ws, None);
    pick(&mut ws, FIRST);
    git(&mut ws, Some(FIRST));
    let stale = named(&ws, CHANGES, "changes.close_diff");
    publish_git(&mut ws, Some(FIRST), &[SECOND]);
    assert_eq!(
        ws.query_action(CHANGES, OPERATE, &stale),
        Err(ActionError::Missing)
    );
    git(&mut ws, Some(FIRST));
    let restored = named(&ws, CHANGES, "changes.close_diff");
    assert_ne!(stale, restored);
    ws.send(CHANGES, CHANGES, message(&stale));
    assert!(!ws.has_outgoing());
    check(&ws, CHANGES, &restored, "Close the diff", true);
}

#[test]
fn close_is_private_and_cannot_retarget_a_replacement_diff() {
    let (_dir, mut ws) = open();
    git(&mut ws, None);
    pick(&mut ws, FIRST);
    let close = "changes.close_diff";
    assert!(
        ws.view_actions(CHANGES, OPERATE)
            .unwrap()
            .actions
            .iter()
            .all(|item| item.target.action != close)
    );
    git(&mut ws, Some(FIRST));
    let first = named(&ws, CHANGES, close);
    let old = check(&ws, CHANGES, &first, "Close the diff", true);
    pick(&mut ws, SECOND);
    // The old provider answer is still visible to the mod, but no longer
    // matches its selection.
    assert_eq!(
        ws.query_action(CHANGES, OPERATE, &first),
        Err(ActionError::Missing)
    );
    git(&mut ws, Some(SECOND));
    let second = named(&ws, CHANGES, close);
    assert_ne!(first, second);
    let current = check(&ws, CHANGES, &second, "Close the diff", true);
    assert_eq!(
        ws.invoke_action(CHANGES, OPERATE, &first, &old),
        Err(ActionError::Stale)
    );
    assert_eq!(
        ws.invoke_action(CHANGES, OPERATE, &first, &current),
        Err(ActionError::Missing)
    );
    // Also reject an already queued local message, outside semantic lookup.
    ws.send(CHANGES, CHANGES, message(&first));
    ws.send(CHANGES, CHANGES, message(&target(close, "unknown")));
    assert!(!ws.has_outgoing());
    let current = check(&ws, CHANGES, &second, "Close the diff", true);
    ws.invoke_action(CHANGES, OPERATE, &second, &current)
        .unwrap();
    one_git_request(&mut ws, Data::map([("diff", false.into())]));
    assert_eq!(
        ws.query_action(CHANGES, OPERATE, &second),
        Err(ActionError::Missing)
    );
    ws.send(CHANGES, CHANGES, message(&second));
    assert!(!ws.has_outgoing());
    pick(&mut ws, SECOND);
    let reopened = named(&ws, CHANGES, close);
    assert_ne!(reopened, second);
    ws.send(CHANGES, CHANGES, message(&second));
    assert!(!ws.has_outgoing());
    git(&mut ws, None);
    ws.send(CHANGES, CHANGES, message(&reopened));
    assert!(!ws.has_outgoing());
    git(&mut ws, Some(SECOND));
    let restored = named(&ws, CHANGES, close);
    assert_ne!(restored, reopened);
    ws.send(CHANGES, CHANGES, "close".into());
    one_git_request(&mut ws, Data::map([("diff", false.into())]));
}

#[test]
fn activity_refresh_shares_both_controls_and_preserves_the_parent_route() {
    let (_dir, mut ws) = open();
    let activity = DEVTOOLS_ACTIVITY;
    let refresh = target("devtools_activity.refresh", "log");
    // Exercise the shipped parent, including the runtime's sender restriction.
    ws.send(
        DEVTOOLS,
        DEVTOOLS,
        Data::map([("select_tab", "activity".into())]),
    );
    one_snapshot(&mut ws, None);
    let initial = check(&ws, activity, &refresh, "Refresh", true);
    ws.invoke_action(activity, OPERATE, &refresh, &initial)
        .unwrap();
    one_snapshot(&mut ws, None);
    ws.send(
        activity,
        activity,
        Data::map([
            ("activity_snapshot", true.into()),
            ("status", "private-event".into()),
            ("events", Data::List(vec![])),
        ]),
    );
    assert_eq!(
        ws.invoke_action(activity, OPERATE, &refresh, &initial),
        Err(ActionError::Stale)
    );
    assert!(!ws.has_outgoing());
    ws.send(activity, activity, Data::map([("via", "click".into())]));
    one_snapshot(&mut ws, Some("click"));
    let loaded = check(&ws, activity, &refresh, "Refresh", true);
    ws.invoke_action(activity, OPERATE, &refresh, &loaded)
        .unwrap();
    one_snapshot(&mut ws, Some("click"));
    ws.send(
        activity,
        activity,
        Data::map([("select_section", "memories".into())]),
    );
    one_snapshot(&mut ws, Some("click"));
    assert_eq!(
        ws.query_action(activity, OPERATE, &refresh),
        Err(ActionError::Missing)
    );
    ws.send(activity, activity, message(&refresh));
    ws.send(
        activity,
        activity,
        Data::map([
            ("action", "devtools_activity.refresh".into()),
            ("id", "unknown".into()),
            ("act", "forget_all".into()),
        ]),
    );
    assert!(!ws.has_outgoing());
    ws.send(DEVTOOLS, activity, "refresh".into());
    one_snapshot(&mut ws, Some("click"));
}

/// Compare the same legacy refresh and publication on both versions of the
/// shipped sidebar, in one process. Exclude workspace setup and warm-up.
#[test]
#[ignore = "set MOONFRAME_SIDEBAR_BASE to an earlier checkout's app directory"]
fn refresh_cost() {
    fn batch(ws: &mut Workspace) -> u128 {
        let start = std::time::Instant::now();
        for _ in 0..100 {
            ws.send(CHANGES, CHANGES, "refresh".into());
            one_git_request(ws, Data::map([("refresh", true.into())]));
            git(ws, None);
            std::hint::black_box(ws.slot(CHANGES).unwrap().view().unwrap());
        }
        start.elapsed().as_nanos() / 100
    }

    let baseline = std::env::var_os("MOONFRAME_SIDEBAR_BASE").unwrap();
    let (_old, mut before) = open_app(Path::new(&baseline));
    let (_new, mut after) = open();
    for ws in [&mut before, &mut after] {
        git(ws, None);
        batch(ws);
    }
    let (mut old, mut new) = (Vec::new(), Vec::new());
    for round in 0..21 {
        if round % 2 == 0 {
            old.push(batch(&mut before));
            new.push(batch(&mut after));
        } else {
            new.push(batch(&mut after));
            old.push(batch(&mut before));
        }
    }
    old.sort_unstable();
    new.sort_unstable();
    eprintln!(
        "median refresh + publication (ns) before={} after={}",
        old[10], new[10]
    );
}
