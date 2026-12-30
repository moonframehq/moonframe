//! Mount a real generated window and use the pane's rendered controls.
//! Simulate only the native provider, which has its own real-repository tests.
use {
    super::*,
    crate::{Acting, AppLayer, Input, Roots, ViewAct, ViewTree},
};

const WINDOW: &str = "window-1#shown";
const REPO: &str = "/code/my-app";
const SOURCE: &str = r#"
local git = use "git-workspace"
return mod {
    agents = true,
    init = function() return { path = "/code/my-app" } end,
    update = function(s, msg) s.path = msg end,
    view = function(s)
        return git { id = "source", path = s.path, message = "untrusted", push = true,
            git = "stage", file = "secrets", confirm = 1, project = "/code/other" }
    end,
}"#;

fn open() -> (tempfile::TempDir, Workspace, String, Data) {
    let user = tempfile::tempdir().unwrap();
    write(user.path(), "mods/window-1/main.luau", SOURCE);
    write(
        user.path(),
        "main.luau",
        r#"return mod {
        view = function() return ui.mount { "window-1", id = "shown" } end,
    }"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        }),
        None,
        user.path().to_owned(),
    );
    let mut ws = Workspace::open(roots, false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let (pane, ask) = outgoing(&mut ws, "status");
    assert!(pane.starts_with("git-workspace#git-"), "{pane}");
    assert_eq!(ask.get("project"), Some(&REPO.into()));
    for field in ["message", "push", "file", "confirm", "commit"] {
        assert_eq!(ask.get(field), None);
    }
    (user, ws, pane, ask)
}

fn outgoing(ws: &mut Workspace, op: &str) -> (String, Data) {
    let mut sent = ws
        .take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == "projects");
    let (_, from, ask) = sent
        .next()
        .unwrap_or_else(|| panic!("missing {op}: {:?}", ws.problems()));
    assert_eq!(ask.get("git"), Some(&op.into()), "{ask:?}");
    assert!(sent.next().is_none());
    (from, ask)
}

fn quiet(ws: &mut Workspace) {
    assert!(ws.take_outbox().iter().all(|(to, ..)| to != "projects"));
}

fn reply(ws: &mut Workspace, pane: &str, ask: &Data, data: Data) {
    let field = |key| ask.get(key).unwrap().clone();
    ws.send(
        "provider:projects",
        pane,
        Data::map([
            ("git_reply", field("git")),
            ("request", field("request")),
            ("project", field("project")),
            ("data", data),
        ]),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn status(count: usize) -> Data {
    let rows = (0..count)
        .map(|n| {
            Data::map([
                ("path", format!("private-{n}.rs").into()),
                (
                    "index",
                    if n == 0 {
                        "A"
                    } else {
                        "."
                    }
                    .into(),
                ),
                ("work", "M".into()),
            ])
        })
        .collect();
    Data::map([
        ("branch", "main".into()),
        ("revision", "reviewed".into()),
        ("branches", Data::List(vec!["main".into(), "topic".into()])),
        ("files", Data::List(rows)),
        ("can_commit", true.into()),
        ("sync", true.into()),
        ("upstream", "origin/main".into()),
        ("ahead", 1.into()),
        ("behind", 0.into()),
    ])
}

fn patch(count: usize) -> Data {
    let lines = (0..count)
        .map(|i| format!("+private line {i}").into())
        .collect();
    Data::map([("lines", Data::List(lines)), ("version", "preview".into())])
}

fn tree(ws: &Workspace, pane: &str) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(pane, &|_| true, &|_, _| None).unwrap()
}

fn action(ws: &Workspace, pane: &str, label: &str) -> Action {
    let view = tree(ws, pane);
    let node = view
        .nodes
        .iter()
        .find(|node| {
            node.local_message
                && (node.name == label || node.name.starts_with(&format!("{label} ")))
        })
        .unwrap_or_else(|| panic!("missing {label} in {}", view.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(pane, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("no click on {label}")
    };
    assert_eq!(owner, pane);
    action
}

fn click(ws: &mut Workspace, pane: &str, label: &str) {
    ws.dispatch(pane, &action(ws, pane, label));
}

fn draft(ws: &mut Workspace, pane: &str, value: &str) {
    let view = tree(ws, pane);
    let field = view.nodes.iter().find(|n| n.role == "textbox").unwrap();
    let Ok(Acting::Fill {
        owner,
        change: Some(change),
        text,
        ..
    }) = ws.view_act(
        pane,
        &|_| true,
        &field.reference,
        &ViewAct::Fill(value.to_owned()),
    )
    else {
        panic!("no draft field")
    };
    assert_eq!(owner, pane);
    ws.send(pane, pane, Input::message(&change, &text));
}

#[test]
fn a_window_can_place_the_pane_but_cannot_drive_or_read_it() {
    let (_user, mut ws, pane, ask) = open();
    reply(&mut ws, &pane, &ask, status(3));
    let lines = tree(&ws, &pane).lines();
    assert!(
        lines.contains("private-1.rs") && !lines.contains("untrusted"),
        "{lines}"
    );
    let direct = crate::TextOf::Mod(pane.clone());
    assert!(ws.drawn_text(&direct).unwrap().contains("private-1.rs"));
    assert!(ws.may_read_text(&pane, &pane));
    for target in [direct, crate::TextOf::Mod(WINDOW.into())] {
        let visible = ws.drawn_text_for(WINDOW, &target).unwrap();
        assert!(!visible.contains("private-"), "{visible}");
    }
    assert!(ws.agent_view(&pane).is_err());
    let visible = ws.agent_views();
    let view = ws
        .view_tree(WINDOW, &|owner| visible.contains(owner), &|_, _| None)
        .unwrap();
    assert!(!view.lines().contains("private-"));
    click(&mut ws, &pane, "Push");
    quiet(&mut ws);
    assert!(tree(&ws, &pane).lines().contains("origin/main"));
    let Action::Send { msg, .. } = action(&ws, &pane, "Confirm Push") else {
        panic!("confirmation must be a local message")
    };
    ws.send(WINDOW, &pane, msg);
    quiet(&mut ws);
    assert!(
        ws.problems()
            .iter()
            .any(|(who, problem)| *who == WINDOW && problem.to_string().contains("guarded"))
    );
}

#[test]
fn picking_a_file_reviews_the_correct_side_and_only_confirmation_writes() {
    for (file, label, op, staged) in [
        ("private-1.rs", "Stage", "stage", false),
        ("private-0.rs", "Unstage", "unstage", true),
    ] {
        let (_user, mut ws, pane, ask) = open();
        reply(&mut ws, &pane, &ask, status(3));
        click(&mut ws, &pane, file);
        let (_, diff) = outgoing(&mut ws, "diff");
        assert_eq!(diff.get("staged"), Some(&staged.into()));
        assert_eq!(diff.get("file"), Some(&file.into()));
        reply(&mut ws, &pane, &diff, patch(4));
        assert!(tree(&ws, &pane).lines().contains("+private line 1"));
        click(&mut ws, &pane, label);
        quiet(&mut ws);
        let confirmation = format!("Confirm {label}");
        let stale = action(&ws, &pane, &confirmation);
        click(&mut ws, &pane, "Cancel");
        click(&mut ws, &pane, label);
        ws.dispatch(&pane, &stale);
        quiet(&mut ws);
        let prompt = tree(&ws, &pane).lines();
        assert!(prompt.contains(REPO) && prompt.contains(file), "{prompt}");
        click(&mut ws, &pane, &confirmation);
        let (from, write) = outgoing(&mut ws, op);
        assert_eq!(from, pane);
        assert_eq!(write.get("file"), Some(&file.into()));
        assert_eq!(write.get("revision"), Some(&"reviewed".into()));
        assert_eq!(write.get("version"), Some(&"preview".into()));
        assert_eq!(write.get("project"), Some(&REPO.into()));
        reply(&mut ws, &pane, &write, Data::map([("ok", true.into())]));
        outgoing(&mut ws, "status");
    }
}

#[test]
fn commit_uses_what_was_typed_and_sync_names_both_sides() {
    for (button, label, op) in [
        ("Commit staged", "Commit", "commit"),
        ("Pull", "Pull", "pull"),
        ("Push", "Push", "push"),
    ] {
        let (_user, mut ws, pane, ask) = open();
        reply(&mut ws, &pane, &ask, status(3));
        draft(&mut ws, &pane, "Typed here");
        click(&mut ws, &pane, button);
        quiet(&mut ws);
        let prompt = tree(&ws, &pane).lines();
        assert!(prompt.contains(REPO) && prompt.contains("main"), "{prompt}");
        if op == "commit" {
            assert!(
                prompt.contains("Typed here")
                    && prompt.contains("private-0.rs")
                    && !prompt.contains("private-1.rs"),
                "{prompt}"
            );
        } else {
            assert!(prompt.contains("origin/main"));
        }
        click(&mut ws, &pane, &format!("Confirm {label}"));
        let (_, write) = outgoing(&mut ws, op);
        assert_eq!(
            write.get("message"),
            (op == "commit").then(|| "Typed here".into()).as_ref()
        );
        assert_eq!(write.get("revision"), Some(&"reviewed".into()));
        assert_eq!(write.get("project"), Some(&REPO.into()));
        assert_eq!(write.get("branch"), None);
    }
}

#[test]
fn branch_history_is_read_only_and_a_repository_switch_discards_old_replies() {
    let (_user, mut ws, pane, ask) = open();
    reply(&mut ws, &pane, &ask, status(3));
    click(&mut ws, &pane, "Branches");
    click(&mut ws, &pane, "topic");
    let (_, history) = outgoing(&mut ws, "history");
    assert_eq!(history.get("branch"), Some(&"topic".into()));
    reply(
        &mut ws,
        &pane,
        &history,
        Data::List(vec![Data::map([
            ("sha", "0123456789".into()),
            ("subject", "First".into()),
            ("author", "User".into()),
            ("date", "2026-01-01".into()),
        ])]),
    );
    click(&mut ws, &pane, "First");
    let (_, show) = outgoing(&mut ws, "show");
    assert_eq!(show.get("sha"), Some(&"0123456789".into()));
    reply(&mut ws, &pane, &show, patch(4));
    let view = tree(&ws, &pane).lines();
    assert!(
        view.contains("+private line 1") && !view.contains("Stage") && !view.contains("Push"),
        "{view}"
    );
    click(&mut ws, &pane, "Changes");
    click(&mut ws, &pane, "Push");
    ws.send(WINDOW, WINDOW, "/code/my_app".into());
    let (other, next) = outgoing(&mut ws, "status");
    assert_ne!(other, pane);
    assert_eq!(next.get("project"), Some(&"/code/my_app".into()));
    reply(&mut ws, &other, &ask, status(3));
    let lines = tree(&ws, &other).lines();
    assert!(
        !lines.contains("private-") && !lines.contains("Confirm Push"),
        "{lines}"
    );
    quiet(&mut ws);
}

#[test]
#[ignore = "manual timing of large Git changes and patch lists while typing"]
fn git_view_cost() {
    let (_user, mut ws, pane, ask) = open();
    reply(&mut ws, &pane, &ask, status(300));
    click(&mut ws, &pane, "private-1.rs");
    let (_, diff) = outgoing(&mut ws, "diff");
    reply(&mut ws, &pane, &diff, patch(1500));
    let mut timings = Vec::new();
    for n in 0..100 {
        let change = Data::map([
            ("draft", true.into()),
            ("value", format!("Draft {n}").into()),
        ]);
        let start = std::time::Instant::now();
        ws.send(&pane, &pane, change);
        timings.push(start.elapsed());
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    timings.sort();
    println!(
        "300 files, 1500 diff lines, draft edit median {:?}, p95 {:?}",
        timings[50], timings[95]
    );
}

#[test]
fn a_narrow_project_pane_drills_into_the_patch_and_rejects_stale_reads() {
    let (_user, mut ws, pane, ask) = open();
    ws.send(
        &pane,
        &pane,
        Data::map([("measured", true.into()), ("width", 300.into())]),
    );
    reply(&mut ws, &pane, &ask, status(3));
    click(&mut ws, &pane, "private-1.rs");
    let (_, first) = outgoing(&mut ws, "diff");
    click(&mut ws, &pane, "Refresh");
    let (_, fresh) = outgoing(&mut ws, "status");
    reply(&mut ws, &pane, &first, patch(4));
    assert!(!tree(&ws, &pane).lines().contains("private line"));
    reply(&mut ws, &pane, &fresh, status(3));
    click(&mut ws, &pane, "private-1.rs");
    let (_, second) = outgoing(&mut ws, "diff");
    reply(&mut ws, &pane, &second, patch(4));
    let lines = tree(&ws, &pane).lines();
    assert!(
        lines.contains("+private line 1") && !lines.contains("private-2.rs"),
        "{lines}"
    );
    click(&mut ws, &pane, "Back");
    let lines = tree(&ws, &pane).lines();
    assert!(
        lines.contains("private-2.rs") && !lines.contains("private line"),
        "{lines}"
    );
    quiet(&mut ws);
}
