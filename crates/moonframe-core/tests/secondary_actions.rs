//! Exercise the actual bundled mods in a private, headless host. No providers run.
#![allow(clippy::unwrap_used)]

use {
    moonframe_core::{
        Acting, Action, ActionError, ActionPermission, ActionScope, AppLayer, Data, Roots,
        SemanticAction, ViewAct, Workspace,
    },
    std::{fs, path::Path},
};

const APP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../app");
/// The usage plugin, laid over the app as a bundle ships it.
const USAGE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/plugins/usage");
const OPERATE: ActionScope<'static> = ActionScope {
    namespace: None,
    permission: ActionPermission::Operate,
};
const READ: ActionScope<'static> = ActionScope {
    permission: ActionPermission::Read,
    ..OPERATE
};

fn open(root: &Path, owner: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        format!(r#"return mod {{ view = function() return ui.mount "{owner}" end }}"#),
    )
    .unwrap();
    // An app from before the plugin (`secondary_cost`'s baseline) has the
    // usage mod built in.
    let usage = !root.join("mods/usage").exists();
    let packages = if usage {
        vec![USAGE.into()]
    } else {
        vec![]
    };
    let roots = Roots::bundled(root.into(), packages, AppLayer {
        path: dir.path().into(),
        keep: vec![owner.into()],
    });
    let ws = Workspace::open_for_window(roots, false, None, Default::default());
    healthy(&ws);
    (dir, ws)
}

fn healthy(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn state(ws: &Workspace, owner: &str) -> Data {
    healthy(ws);
    ws.slot(owner).unwrap().state().unwrap().unwrap()
}

fn message(target: &SemanticAction) -> Data {
    Data::map([
        ("action", target.action.as_str().into()),
        ("id", target.id.as_str().into()),
    ])
}

// Discover by the existing accessible label, independently of the public id.
fn control(ws: &Workspace, owner: &str, action: &str, label: &str) -> SemanticAction {
    healthy(ws);
    let tree = ws
        .view_tree(owner, &|name| name == owner, &|_, _| None)
        .unwrap();
    let node = tree
        .nodes
        .iter()
        .find(|node| {
            node.name.starts_with(label)
                && node.semantic.as_ref().is_some_and(|t| t.action == action)
        })
        .unwrap_or_else(|| panic!("missing {action} {label}: {}", tree.lines()));
    assert_eq!(node.role, "button");
    assert!(!node.disabled && node.local_message);
    let target = node.semantic.clone().unwrap();
    assert_eq!(
        ws.view_act(owner, &|n| n == owner, &node.reference, &ViewAct::Click),
        Ok(Acting::Send {
            owner: owner.into(),
            action: Action::Send {
                to: None,
                msg: message(&target),
            }
        })
    );
    let snapshot = ws.query_action(owner, READ, &target).unwrap();
    assert!(!snapshot.item.ambiguous && snapshot.item.supported);
    let catalog = ws.view_actions(owner, READ).unwrap();
    let public = format!("{:?} {:?}", catalog.data(), snapshot.data());
    assert!(!public.contains("private"), "{public}");
    // The declaration API binds rows and buttons. Columns share the target.
    if !matches!(action, "looks.tabs" | "usage.select") {
        let report = ws
            .explain_action(owner, READ, &target, &snapshot.revision, None)
            .unwrap();
        let declared = report.get("declared").unwrap().get("action").unwrap();
        assert_eq!(declared.get("enabled"), Some(&true.into()));
        let effects = if matches!(action, "looks.layout" | "status.refresh" | "usage.toggle") {
            vec![Data::from("send")]
        } else {
            vec![]
        };
        assert_eq!(declared.get("effects"), Some(&Data::List(effects)));
    }
    target
}

fn invoke(ws: &mut Workspace, owner: &str, target: &SemanticAction) -> String {
    let revision = ws.query_action(owner, OPERATE, target).unwrap().revision;
    let foreign = ActionScope {
        namespace: Some("other"),
        ..OPERATE
    };
    for scope in [READ, foreign] {
        assert_eq!(
            ws.invoke_action(owner, scope, target, &revision),
            Err(ActionError::Unauthorized)
        );
    }
    ws.invoke_action(owner, OPERATE, target, &revision).unwrap();
    healthy(ws);
    revision
}

fn expired(ws: &mut Workspace, owner: &str, target: &SemanticAction, revision: &str) {
    assert_eq!(
        ws.invoke_action(owner, OPERATE, target, revision),
        Err(ActionError::Stale)
    );
    assert_eq!(
        ws.query_action(owner, READ, target),
        Err(ActionError::Missing)
    );
    let before = state(ws, owner);
    ws.send(owner, owner, message(target));
    assert_eq!(state(ws, owner), before);
    assert!(!ws.has_outgoing());
}

#[test]
fn looks_preserves_public_ids_selection_and_legacy_publications() {
    let owner = "looks";
    let (_dir, mut ws) = open(Path::new(APP), owner);
    for (action, key, legacy, id, label) in [
        (
            "looks.layout",
            "layout",
            "layout",
            "joined",
            "Over the editor",
        ),
        ("looks.tabs", "tabs", "look", "curved", "Curved"),
        (
            "looks.layout",
            "layout",
            "layout",
            "across",
            "Across the window",
        ),
        (
            "looks.tabs",
            "tabs",
            "look",
            "stylesheet",
            "As style.luau says",
        ),
        ("looks.layout", "layout", "layout", "auto", "Automatic"),
    ] {
        let target = control(&ws, owner, action, label);
        assert_eq!(target.id, id);
        let rev = invoke(&mut ws, owner, &target);
        assert!(ws.query_action(owner, READ, &target).unwrap().item.selected);
        let topic = ws.topic(owner).unwrap().clone();
        let expected = (!matches!(id, "stylesheet" | "auto")).then(|| Data::from(id));
        assert_eq!(topic.get(key), expected.as_ref());
        assert_eq!(
            ws.invoke_action(owner, OPERATE, &target, &rev),
            Err(ActionError::Stale)
        );
        ws.send(owner, owner, Data::map([(legacy, id.into())]));
        assert_eq!(ws.topic(owner), Some(&topic));
    }
    let before = state(&ws, owner);
    ws.send(
        owner,
        owner,
        Data::map([
            ("action", "looks.layout".into()),
            ("id", "curved".into()),
            ("look", "pills".into()),
        ]),
    );
    assert_eq!(state(&ws, owner), before);
    assert!(!ws.has_outgoing());
}

fn git(root: &str) -> Data {
    Data::map([
        ("repository", true.into()),
        ("root", root.into()),
        ("branch", "private-branch".into()),
        ("changed", Data::Integer(0)),
        ("ahead", Data::Integer(0)),
        ("behind", Data::Integer(0)),
    ])
}

#[test]
fn status_exposes_only_the_sheet_and_read_only_refresh() {
    let owner = "status";
    let (_dir, mut ws) = open(Path::new(APP), owner);
    ws.set_host("git", git("/private/a"));
    let toggle = control(&ws, owner, "status.toggle", "⎇ private-branch");
    let closed = invoke(&mut ws, owner, &toggle);
    expired(&mut ws, owner, &toggle, &closed);
    let refresh = control(&ws, owner, "status.refresh", "refresh-cw");
    let tree = ws.view_tree(owner, &|_| true, &|_, _| None).unwrap();
    for (name, disabled) in [("Commit", true), ("Push", false)] {
        assert!(
            tree.nodes
                .iter()
                .any(|n| n.name == name && n.disabled == disabled && n.semantic.is_none())
        );
    }
    assert!(
        ws.view_actions(owner, READ)
            .unwrap()
            .actions
            .iter()
            .all(|a| matches!(a.target.action.as_str(), "status.toggle" | "status.refresh"))
    );
    invoke(&mut ws, owner, &refresh);
    assert_eq!(ws.take_outbox(), vec![(
        "git".into(),
        owner.into(),
        "refresh".into()
    )]);
    let rev = ws.view_actions(owner, READ).unwrap().revision;
    ws.set_host("git", git("/private/b"));
    expired(&mut ws, owner, &refresh, &rev);
    let next = control(&ws, owner, "status.refresh", "refresh-cw");
    let rev = ws.view_actions(owner, READ).unwrap().revision;
    ws.send(owner, owner, "close".into());
    ws.send(owner, owner, "toggle".into());
    expired(&mut ws, owner, &next, &rev);
    ws.send(
        owner,
        owner,
        Data::map([
            ("action", "status.refresh".into()),
            ("id", "unknown".into()),
            ("push", true.into()),
        ]),
    );
    assert!(!ws.has_outgoing());
    let next = control(&ws, owner, "status.refresh", "refresh-cw");
    let rev = ws.view_actions(owner, READ).unwrap().revision;
    ws.clear_host("git", None);
    expired(&mut ws, owner, &next, &rev);
}

/// Opening the sheet asks the provider for fresh countdowns, and nothing
/// more: no service is asked, and no sign-in read.
fn asked_for_countdowns(ws: &mut Workspace) {
    assert_eq!(ws.take_outbox(), vec![(
        "usage".into(),
        "usage".into(),
        "show".into()
    )]);
}

fn usage(first: &str) -> Data {
    let providers = [(first, "One"), ("private-2", "Two")]
        .into_iter()
        .map(|(id, name)| {
            Data::map([
                ("id", id.into()),
                ("name", name.into()),
                ("email", "private@example.invalid".into()),
                ("access", "needed".into()),
                ("windows", Data::List(vec![])),
                ("balances", Data::List(vec![])),
                ("sections", Data::List(vec![])),
            ])
        })
        .collect();
    Data::map([
        ("providers", Data::List(providers)),
        ("headline", Data::List(vec![first.into()])),
        ("host", "private-host".into()),
    ])
}

#[test]
fn usage_catalog_tracks_the_shown_service_even_after_fallback() {
    fn selected(ws: &Workspace, label: &str) {
        let shown = control(ws, "usage", "usage.select", label);
        let catalog = ws.view_actions("usage", READ).unwrap();
        let mut active = catalog
            .actions
            .iter()
            .filter(|item| item.target.action == "usage.select" && item.selected);
        assert_eq!(active.next().map(|item| &item.target), Some(&shown));
        assert!(active.next().is_none());
    }

    let (_dir, mut ws) = open(Path::new(APP), "usage");
    ws.set_host("usage", usage("private-1"));
    ws.send("usage", "usage", "open".into());
    asked_for_countdowns(&mut ws);
    selected(&ws, "One");
    let second = control(&ws, "usage", "usage.select", "Two");
    invoke(&mut ws, "usage", &second);
    selected(&ws, "Two");
    ws.send("usage", "usage", Data::map([("tab", "private-1".into())]));
    selected(&ws, "One");
    // The stored tab is gone. The sheet now shows the new headline service.
    ws.set_host("usage", usage("private-new"));
    selected(&ws, "One");
    assert!(!ws.has_outgoing());
}

#[test]
fn usage_navigation_never_grants_access_or_retargets_a_replaced_service() {
    let owner = "usage";
    let (_dir, mut ws) = open(Path::new(APP), owner);
    ws.set_host(owner, usage("private-1"));
    let open = control(&ws, owner, "usage.toggle", "One");
    let rev = ws.view_actions(owner, READ).unwrap().revision;
    ws.set_host(owner, usage("private-new"));
    expired(&mut ws, owner, &open, &rev);
    let open = control(&ws, owner, "usage.toggle", "One");
    let rev = invoke(&mut ws, owner, &open);
    asked_for_countdowns(&mut ws);
    expired(&mut ws, owner, &open, &rev);
    assert_eq!(state(&ws, owner).get("tab"), Some(&"private-new".into()));
    let tree = ws.view_tree(owner, &|_| true, &|_, _| None).unwrap();
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.name == "Allow" && n.semantic.is_none())
    );
    assert!(
        ws.view_actions(owner, READ)
            .unwrap()
            .actions
            .iter()
            .all(|a| matches!(a.target.action.as_str(), "usage.toggle" | "usage.select"))
    );
    let select = control(&ws, owner, "usage.select", "Two");
    invoke(&mut ws, owner, &select);
    let selected = state(&ws, owner);
    assert_eq!(selected.get("tab"), Some(&"private-2".into()));
    let first = control(&ws, owner, "usage.select", "One");
    let rev = ws.view_actions(owner, READ).unwrap().revision;
    ws.send(owner, owner, "close".into());
    expired(&mut ws, owner, &first, &rev);
    ws.send(owner, owner, Data::map([("open", "private-new".into())]));
    asked_for_countdowns(&mut ws);
    ws.send(owner, owner, Data::map([("tab", "private-2".into())]));
    assert_eq!(state(&ws, owner), selected);
    ws.send(
        owner,
        owner,
        Data::map([
            ("action", "usage.select".into()),
            ("id", "unknown".into()),
            ("tab", "forged".into()),
        ]),
    );
    assert_eq!(state(&ws, owner), selected);
    assert!(!ws.has_outgoing());
}

// Exercise raw Luau callbacks in the real VM, including two messages in
// one cascade before the host has had a chance to render another view.
#[test]
fn luau_rechecks_queued_targets_before_redraw() {
    let dir = tempfile::tempdir().unwrap();
    let mut source = String::new();
    for name in ["looks", "status", "usage"] {
        let root = if name == "usage" {
            USAGE
        } else {
            APP
        };
        let code =
            fs::read_to_string(Path::new(root).join(format!("mods/{name}/main.luau"))).unwrap();
        source.push_str(&format!("local {name} = (function()\n{code}\nend)()\n"));
    }
    source.push_str(r#"
return mod {
    init = function()
        local s = status.init({message = "private-draft"})
        local app = { git = { repository = true, root = "private", branch = "main", changed = 0, ahead = 0, behind = 0 } }
        local toggle = status.view(s, app)[1][1].msg
        status.update(s, toggle)
        status.update(s, toggle)
        assert(s.open and s.message == "private-draft")
        local sheet = status.view(s, app)[1]
        local refresh = sheet.content[4][4].msg
        status.update(s, "close")
        local _, sends = status.update(s, refresh)
        assert(not sends and not s.open)
        status.update(s, "toggle")
        local _, reopened = status.update(s, refresh)
        assert(not reopened and s.open)
        status.update(s, {reply = "status", action = "commit", ok = true})
        assert(s.message == "" and s.result.ok)

        local u = usage.init({open = true, tab = "private"})
        local provider = { id = "private", name = "Example", windows = {}, balances = {}, sections = {} }
        local bar = usage.view(u, {usage = {providers = {provider}, headline = {}}})
        local pick = bar[1][1].msg
        usage.update(u, pick)
        usage.update(u, pick)
        assert(not u.open and u.tab == "private")
        usage.update(u, "open")
        usage.update(u, pick)
        assert(u.open)
        usage.update(u, "close")
        local failed = usage.view(u, {usage = {providers = {}, headline = {}, error = "private-error"}})
        usage.update(u, pick)
        assert(not u.open)
        usage.update(u, failed[1][1].msg)
        assert(u.open)

        local l = looks.init()
        local page = looks.view(l, {})
        for _, tile in page[2] do
            if type(tile) == "table" and tile.class == "look-tile" then
                local _, effects = looks.update(l, tile.msg)
                assert(tile.semantic == tile.msg and effects[1].to == "topic:looks")
                assert(effects[1].msg.tabs == (if tile.msg.id == "stylesheet" then nil else tile.msg.id))
            end
        end
        return {}
    end,
    view = function() return ui.row {} end,
}
"#);
    fs::write(dir.path().join("main.luau"), source).unwrap();
    let roots = Roots::bundled(APP.into(), vec![USAGE.into()], AppLayer {
        path: dir.path().into(),
        keep: vec![],
    });
    healthy(&Workspace::open_for_window(
        roots,
        false,
        None,
        Default::default(),
    ));
}

#[test]
#[ignore = "set MOONFRAME_SECONDARY_BASE to an unmodified app directory"]
fn secondary_cost() {
    fn batch(ws: &mut Workspace, owner: &str, pair: &[Data; 2]) -> u128 {
        let start = std::time::Instant::now();
        for msg in pair.iter().cycle().take(40) {
            ws.send(owner, owner, msg.clone());
            std::hint::black_box(ws.slot(owner).unwrap().view().unwrap());
        }
        let elapsed = start.elapsed().as_nanos() / 40;
        healthy(ws);
        elapsed
    }

    let baseline = std::env::var_os("MOONFRAME_SECONDARY_BASE").unwrap();
    for (owner, pair) in [
        (
            "looks",
            ["joined", "auto"].map(|layout| Data::map([("layout", layout.into())])),
        ),
        ("status", ["toggle", "close"].map(Data::from)),
        ("usage", ["open", "close"].map(Data::from)),
    ] {
        let (_old, mut before) = open(Path::new(&baseline), owner);
        let (_new, mut after) = open(Path::new(APP), owner);
        let mut samples = [Vec::new(), Vec::new()];
        let mut workspaces = [&mut before, &mut after];
        for ws in &mut workspaces {
            if owner == "status" {
                ws.set_host("git", git("/private/a"));
            } else if owner == "usage" {
                ws.set_host("usage", usage("private-1"));
            }
            batch(ws, owner, &pair);
        }
        for round in 0..21 {
            for index in [round % 2, 1 - round % 2] {
                samples[index].push(batch(workspaces[index], owner, &pair));
            }
        }
        let [old, new] = samples.map(|mut times| {
            times.sort_unstable();
            times[times.len() / 2]
        });
        eprintln!("{owner} median ns/update + view before={old} after={new}");
    }
}
