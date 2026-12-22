//! Prove that Explorer (threshold edit), a populated Relay sidebar (private
//! layout offer with zero conversation-ID disclosure), and local component
//! edits all run through one generic [ReviewController] and declarative UI.

use {
    crate::{
        source_files::CommitError,
        window_agent::{
            AgentClient, client,
            proposal::{
                layout::{LayoutGrant, LayoutPick, LayoutSession},
                threshold::{ThresholdGrant, ThresholdMode},
            },
            review::{
                LayoutReviewAdapter, LocalReviewAdapter, ReviewAdapter, ReviewBridge,
                ReviewController, ReviewCopy, ReviewError, ReviewStage, ReviewSummary,
                ThresholdReviewAdapter,
            },
        },
    },
    moonframe_core::{CaptureGrant, Data, Input, Node, SHELL, SemanticAction, Workspace},
    serde_json::Value,
    std::{
        fs,
        path::Path,
        sync::{Arc, mpsc},
        thread,
        time::Duration,
    },
    tempfile::TempDir,
};

const REVIEWED_WRITES: bool = cfg!(any(
    target_os = "macos",
    target_os = "linux",
    target_os = "windows"
));
const WAIT: Duration = Duration::from_secs(5);
const EXPLORER_FILE: &str = "mods/explorer/main.luau";
const EXPLORER_SRC: &str = include_str!("../../../../../app/mods/explorer/main.luau");
const RELAY_FILE: &str = "components/conversation-list.luau";
const RELAY_SRC: &str = include_str!("../../../../../app/components/conversation-list.luau");
const RELAY_INTENT: &str = "Move time below the name under 280 points";
const RELAY_REQUEST: &str = "Keep the time visible in a narrow sidebar";

/// Generic host driver with zero app-specific dispatch.
/// Works identically for Explorer, Relay, and local component adapters.
fn drive_review<A: ReviewAdapter>(
    ws: &mut Workspace,
    root: &Path,
    file: &str,
    mut controller: ReviewController<A>,
    run_worker: impl FnOnce(A::Job) -> Result<A::Checked, ReviewError> + Send + 'static,
    decision: ReviewDecision<'_>,
) -> Result<(ReviewSummary, Option<A::Inverse>), ReviewError> {
    assert_eq!(controller.stage(), ReviewStage::Ready);
    let job = controller.prepare(ws)?;
    assert_eq!(controller.stage(), ReviewStage::Checking);
    let checked = thread::spawn(move || run_worker(job))
        .join()
        .expect("worker thread panicked")?;
    let summary = {
        let (summary, _preview) = controller.finish(ws, checked)?;
        summary.clone()
    };
    assert_eq!(controller.stage(), ReviewStage::Previewing);
    match decision {
        ReviewDecision::Reject => {
            controller.reject();
            assert_eq!(controller.stage(), ReviewStage::Closed);
            let current = fs::read_to_string(root.join(file)).unwrap();
            assert_eq!(
                controller.approve(ws, &current).err(),
                Some(ReviewError::Denied)
            );
            Ok((summary, None))
        },
        ReviewDecision::Conflict(tampered) => {
            let err = controller.approve(ws, tampered).err();
            assert_eq!(controller.stage(), ReviewStage::Closed);
            assert_eq!(err, Some(ReviewError::Conflict));
            Err(ReviewError::Conflict)
        },
        ReviewDecision::MutatePeerThenApprove(mutate) => {
            mutate(ws);
            let current = fs::read_to_string(root.join(file)).unwrap();
            let err = controller.approve(ws, &current).err();
            assert_eq!(controller.stage(), ReviewStage::Closed);
            assert_eq!(err, Some(ReviewError::Stale));
            Err(ReviewError::Stale)
        },
        ReviewDecision::Approve => {
            let current = fs::read_to_string(root.join(file)).unwrap();
            let approved = controller.approve(ws, &current)?;
            assert_eq!(controller.stage(), ReviewStage::Approved);
            let receipt = approved
                .commit(root.canonicalize().unwrap(), || {})
                .expect("start commit_reviewed");
            let result = receipt.recv_timeout(WAIT).unwrap();
            if !REVIEWED_WRITES {
                assert_eq!(result, Err(CommitError::Unsupported));
                assert_eq!(fs::read_to_string(root.join(file)).unwrap(), current);
                return Ok((summary, None));
            }
            assert_eq!(result, Ok(()));
            controller.written()?;
            assert_eq!(controller.stage(), ReviewStage::Written);
            ws.reload();
            assert!(ws.problems().is_empty(), "{:?}", ws.problems());
            let inverse = controller.loaded(ws)?;
            assert_eq!(controller.stage(), ReviewStage::Loaded);
            Ok((summary, inverse))
        },
    }
}

enum ReviewDecision<'a> {
    Reject,
    Conflict(&'a str),
    MutatePeerThenApprove(Box<dyn FnOnce(&mut Workspace) + 'a>),
    Approve,
}

fn confirm_dialog_round_trip(summary: &ReviewSummary, accept: bool) {
    let dir = tempfile::tempdir().unwrap();
    let components = dir.path().join("components");
    fs::create_dir(&components).unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/components");
    for file in ["confirm.luau", "dialog.luau"] {
        fs::copy(app.join(file), components.join(file)).unwrap();
    }
    fs::write(
        dir.path().join("main.luau"),
        ReviewSummary::review_shell_luau(),
    )
    .unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    ws.set_host("review", summary.to_data());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(ReviewSummary::decision(&ws), None);
    let rendered = format!("{:?}", ws.shell().view().unwrap());
    assert!(rendered.contains(&summary.title));
    assert!(rendered.contains(&summary.message));
    for item in &summary.items {
        assert!(rendered.contains(&item.label), "missing {}", item.label);
        assert!(rendered.contains(&item.detail), "missing {}", item.detail);
    }
    for secret in [
        "private-",
        "conversation-list",
        "SIZE_MIN_WIDTH",
        "TIME_BELOW_MINIMUM",
    ] {
        assert!(!rendered.contains(secret), "leaked secret {secret}");
    }
    ws.send(
        SHELL,
        SHELL,
        Data::from(if accept {
            "confirm"
        } else {
            "cancel"
        }),
    );
    assert_eq!(ReviewSummary::decision(&ws), Some(accept));
    assert!(!ws.has_outgoing());
}

// ---------------------------------------------------------------------------
// Explorer fixture (threshold edit + width sampling + selective undo)
// ---------------------------------------------------------------------------

const FILES_GRANT: CaptureGrant<'static> = CaptureGrant {
    owner: "explorer#files",
    inputs: &["files"],
};
const EXPLORER_GRANTS: &[CaptureGrant<'static>] = &[FILES_GRANT, CaptureGrant {
    owner: "explorer",
    inputs: &["files"],
}];

fn explorer_project() -> (TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(root.join("mods/explorer")).unwrap();
    fs::create_dir(root.join("components")).unwrap();
    fs::write(root.join(EXPLORER_FILE), EXPLORER_SRC).unwrap();
    fs::copy(
        repo.join("app/components/file-icon.luau"),
        root.join("components/file-icon.luau"),
    )
    .unwrap();
    fs::write(
        root.join("main.luau"),
        r#"return mod {
            view = function()
                return ui.row {
                    ui.mount "explorer",
                    ui.mount { "explorer", id = "files", props = { framed = true, id = "files", paneWidth = 239 } },
                }
            end,
        }"#,
    )
    .unwrap();
    let mut ws = Workspace::open(root.as_path(), false);
    ws.set_host(
        "files",
        Data::map([
            ("root", "Sample".into()),
            ("path", "/sample".into()),
            ("available", true.into()),
            (
                "dirs",
                Data::map([
                    (
                        "",
                        Data::List(vec![
                            Data::map([("name", "docs".into()), ("dir", true.into())]),
                            Data::map([("name", "tests".into()), ("dir", true.into())]),
                            Data::map([("name", "main.rs".into()), ("size", 12000_i64.into())]),
                        ]),
                    ),
                    (
                        "docs",
                        Data::List(vec![Data::map([
                            ("name", "notes.txt".into()),
                            ("size", 728_i64.into()),
                        ])]),
                    ),
                    (
                        "tests",
                        Data::List(vec![Data::map([
                            ("name", "case.rs".into()),
                            ("size", 2500_i64.into()),
                        ])]),
                    ),
                ]),
            ),
        ]),
    );
    ws.send(
        FILES_GRANT.owner,
        FILES_GRANT.owner,
        Data::map([("select", "main.rs".into()), ("root", "/sample".into())]),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

fn explorer_copy() -> ReviewCopy {
    ReviewCopy::new(
        "file sizes",
        "Checked widths",
        "Size visible",
        "Size hidden",
    )
    .with_note("Only the threshold changes. Open folders and selection stay.")
}

fn explorer_apply_adapter(ws: &Workspace) -> ThresholdReviewAdapter {
    let target = SemanticAction {
        action: "explorer.select".into(),
        id: "/sample/main.rs".into(),
    };
    let grant = ThresholdGrant::new(
        "explorer",
        EXPLORER_SRC,
        target,
        "file_size",
        "SIZE_MIN_WIDTH",
        240,
        &[("size", 232, "Show file sizes from 232 points")],
    )
    .unwrap();
    let rev = ws
        .component_revision(FILES_GRANT.owner, FILES_GRANT)
        .unwrap();
    ThresholdReviewAdapter::new(
        ThresholdMode::Apply(grant),
        FILES_GRANT.owner,
        rev,
        Some("size".into()),
        EXPLORER_GRANTS.to_vec(),
        explorer_copy(),
    )
    .unwrap()
    .with_width_samples("paneWidth", vec![210, 239, 280])
}

#[test]
fn explorer_threshold_runs_through_generic_review_controller_and_selective_undo() {
    let (dir, mut ws) = explorer_project();

    // 1. Rejection leaves disk unchanged and drives the shared confirm UI.
    let controller = ReviewController::new(explorer_apply_adapter(&ws));
    let (summary, inv) = drive_review(
        &mut ws,
        dir.path(),
        EXPLORER_FILE,
        controller,
        |job| job.run(),
        ReviewDecision::Reject,
    )
    .unwrap();
    assert!(inv.is_none());
    assert_eq!(summary.title, "Review change");
    assert_eq!(
        summary.message,
        "Minimum width for file sizes changes from 240 to 232 pt."
    );
    assert_eq!(summary.items.len(), 3);
    assert_eq!(summary.items[0].label, "210 pt");
    assert_eq!(summary.items[0].detail, "Size hidden");
    assert_eq!(summary.items[1].label, "239 pt");
    assert_eq!(summary.items[1].detail, "Size visible");
    assert_eq!(summary.items[2].label, "280 pt");
    assert_eq!(summary.items[2].detail, "Size visible");
    confirm_dialog_round_trip(&summary, false);
    assert_eq!(
        fs::read_to_string(dir.path().join(EXPLORER_FILE)).unwrap(),
        EXPLORER_SRC
    );

    // 2. Disk conflict returns ReviewError::Conflict and leaves disk unchanged.
    let controller = ReviewController::new(explorer_apply_adapter(&ws));
    assert_eq!(
        drive_review(
            &mut ws,
            dir.path(),
            EXPLORER_FILE,
            controller,
            |job| job.run(),
            ReviewDecision::Conflict("-- modified externally\n"),
        )
        .err(),
        Some(ReviewError::Conflict)
    );
    assert_eq!(
        fs::read_to_string(dir.path().join(EXPLORER_FILE)).unwrap(),
        EXPLORER_SRC
    );

    // 3. Stale peer (unmounted base changes while picked mount stays at main.rs) invalidates approval.
    let controller = ReviewController::new(explorer_apply_adapter(&ws));
    assert_eq!(
        drive_review(
            &mut ws,
            dir.path(),
            EXPLORER_FILE,
            controller,
            |job| job.run(),
            ReviewDecision::MutatePeerThenApprove(Box::new(|ws| {
                ws.send(
                    "explorer",
                    "explorer",
                    Data::map([("collapse", true.into())]),
                );
            })),
        )
        .err(),
        Some(ReviewError::Stale)
    );
    assert_eq!(
        fs::read_to_string(dir.path().join(EXPLORER_FILE)).unwrap(),
        EXPLORER_SRC
    );

    // 4. Approve apply -> commits, reloads, verifies both mounts, returns inverse ThresholdMode::Undo.
    let controller = ReviewController::new(explorer_apply_adapter(&ws));
    let (summary, inverse) = drive_review(
        &mut ws,
        dir.path(),
        EXPLORER_FILE,
        controller,
        |job| job.run(),
        ReviewDecision::Approve,
    )
    .unwrap();
    confirm_dialog_round_trip(&summary, true);
    if !REVIEWED_WRITES {
        assert!(inverse.is_none());
        assert_eq!(
            fs::read_to_string(dir.path().join(EXPLORER_FILE)).unwrap(),
            EXPLORER_SRC
        );
        return;
    }
    let inverse = inverse.expect("apply returns undo grant");
    assert_ne!(
        fs::read_to_string(dir.path().join(EXPLORER_FILE)).unwrap(),
        EXPLORER_SRC
    );

    // 5. Do user work after apply: open both folders and select docs/notes.txt.
    for folder in ["docs", "tests"] {
        ws.send(
            FILES_GRANT.owner,
            FILES_GRANT.owner,
            Data::map([("toggle", folder.into()), ("root", "/sample".into())]),
        );
    }
    ws.send(
        FILES_GRANT.owner,
        FILES_GRANT.owner,
        Data::map([
            ("select", "docs/notes.txt".into()),
            ("root", "/sample".into()),
        ]),
    );

    // 6. Selective undo through the exact same generic driver restores bytes and preserves work.
    let rev = ws
        .component_revision(FILES_GRANT.owner, FILES_GRANT)
        .unwrap();
    let undo_adapter = ThresholdReviewAdapter::new(
        inverse,
        FILES_GRANT.owner,
        rev,
        None,
        EXPLORER_GRANTS.to_vec(),
        explorer_copy(),
    )
    .unwrap()
    .with_width_samples("paneWidth", vec![210, 239, 280]);
    let (undo_summary, next) = drive_review(
        &mut ws,
        dir.path(),
        EXPLORER_FILE,
        ReviewController::new(undo_adapter),
        |job| job.run(),
        ReviewDecision::Approve,
    )
    .unwrap();
    assert!(next.is_none());
    assert_eq!(undo_summary.title, "Review undo");
    assert_eq!(undo_summary.items[1].detail, "Size hidden");
    assert_eq!(
        fs::read_to_string(dir.path().join(EXPLORER_FILE)).unwrap(),
        EXPLORER_SRC
    );

    let state = ws
        .slot(FILES_GRANT.owner)
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(state.get("selected"), Some(&Data::from("docs/notes.txt")));
    let open = state.get("open").unwrap();
    assert_eq!(open.get("docs"), Some(&Data::Bool(true)));
    assert_eq!(open.get("tests"), Some(&Data::Bool(true)));
}

// ---------------------------------------------------------------------------
// Relay fixture (private layout offer, zero conversation-ID disclosure, 3 mounts)
// ---------------------------------------------------------------------------

const RELAY_BASE: &str = "sidebar";
const RELAY_PICK: &str = "sidebar#narrow";
const RELAY_EDGE: &str = "sidebar#boundary";

fn relay_grant(owner: &'static str) -> CaptureGrant<'static> {
    CaptureGrant {
        owner,
        inputs: &["relay"],
    }
}

fn relay_publish(ws: &mut Workspace, selected: &str, search: &str) {
    let conversations = [
        ("private-a", "Example", "9:41"),
        ("private-b", "Bea", "9:42"),
    ]
    .map(|(id, name, time)| {
        Data::map([
            ("id", id.into()),
            ("name", name.into()),
            ("time", time.into()),
        ])
    });
    ws.set_host(
        "relay",
        Data::map([
            ("conversations", Data::List(conversations.into())),
            ("selected", selected.into()),
            ("search", search.into()),
            ("filter", "all".into()),
        ]),
    );
}

fn relay_project() -> (TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(root.join("mods/sidebar")).unwrap();
    fs::create_dir(root.join("components")).unwrap();
    fs::write(
        root.join("main.luau"),
        r#"return mod { view = function()
            return ui.row {
                ui.mount "sidebar",
                ui.mount { "sidebar", id = "narrow", props = { paneWidth = 260 } },
                ui.mount { "sidebar", id = "boundary", props = { paneWidth = 280 } },
            }
        end }"#,
    )
    .unwrap();
    fs::copy(
        repo.join("examples/relay/mods/sidebar/main.luau"),
        root.join("mods/sidebar/main.luau"),
    )
    .unwrap();
    for name in [
        "conversation-list",
        "avatar",
        "count-bubble",
        "pill-tabs",
        "search-field",
        "kbd",
    ] {
        let file = format!("components/{name}.luau");
        fs::copy(repo.join("app").join(&file), root.join(file)).unwrap();
    }
    let mut ws = Workspace::open_for_window(
        root.as_path(),
        false,
        None,
        [("messaging".into(), true)].into(),
    );
    relay_publish(&mut ws, "private-a", "");
    ws.send(
        RELAY_BASE,
        RELAY_BASE,
        Data::map([("pane", true.into()), ("width", 320_i64.into())]),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

fn first_layout_row(node: &Node) -> Option<&Node> {
    if node.has_public_layout() {
        return Some(node);
    }
    if let Node::Stack(s) = node {
        return s.children.iter().find_map(first_layout_row);
    }
    None
}

fn relay_copy() -> ReviewCopy {
    ReviewCopy::new(
        "inline time",
        "Checked sidebars",
        "Time inline",
        "Time below the name",
    )
}

fn relay_offer() -> LayoutGrant {
    LayoutGrant::new(
        "conversation-list",
        RELAY_SRC,
        "time_inline",
        "TIME_BELOW_MINIMUM",
        0,
        280,
        RELAY_INTENT,
    )
    .unwrap()
    .with_request(RELAY_REQUEST)
    .unwrap()
}

fn open_relay_controller(
    ws: &Workspace,
    grant: LayoutGrant,
    undo: bool,
) -> (
    ReviewController<LayoutReviewAdapter>,
    AgentClient,
    client::Proposal,
) {
    let rev = ws
        .component_revision(RELAY_PICK, relay_grant(RELAY_PICK))
        .unwrap();
    let row = first_layout_row(ws.slot(RELAY_PICK).unwrap().view().unwrap()).unwrap();
    assert!(row.semantic_action().is_none());
    let (mut session, peer) = LayoutSession::open(
        ws,
        LayoutPick {
            owner: RELAY_PICK,
            revision: &rev,
            row,
        },
        &[RELAY_PICK, RELAY_EDGE, RELAY_BASE].map(relay_grant),
        grant,
        Arc::new(|| {}),
    )
    .unwrap();
    let send = |request: Value| {
        let reply = peer.submit(request).unwrap();
        session.drain(ws);
        let public = reply.try_recv().unwrap();
        let text = public.to_string();
        for private in [
            "private-",
            "Example",
            "Bea",
            "9:41",
            "9:42",
            "sidebar#",
            "conversation-list",
            "TIME_BELOW_MINIMUM",
            "select_chat",
        ] {
            assert!(!text.contains(private), "private leak: {text}");
        }
        public
    };
    let proposal = if undo {
        client::undo(send)
    } else {
        client::propose(RELAY_REQUEST, send)
    }
    .unwrap();
    assert_eq!(proposal.description["action_permission"], "none");
    assert_eq!(proposal.picked["permission"], "none");
    let controller = ReviewController::new(LayoutReviewAdapter::new(session, relay_copy()));
    (controller, peer, proposal)
}

#[test]
fn relay_private_layout_runs_through_same_generic_review_controller_and_selective_undo() {
    let (dir, mut ws) = relay_project();

    // 1. Rejection -> no disk write, peer observes "denied".
    let (controller, peer, proposal) = open_relay_controller(&ws, relay_offer(), false);
    let (summary, inv) = drive_review(
        &mut ws,
        dir.path(),
        RELAY_FILE,
        controller,
        |job| job.run_inert(|_, _, _| Ok(())).map_err(ReviewError::from),
        ReviewDecision::Reject,
    )
    .unwrap();
    assert!(inv.is_none());
    assert_eq!(summary.items.len(), 3);
    assert_eq!(summary.items[0].label, "260 pt");
    assert_eq!(summary.items[0].detail, "Time below the name");
    assert_eq!(summary.items[1].label, "280 pt");
    assert_eq!(summary.items[1].detail, "Time inline");
    assert_eq!(summary.items[2].label, "320 pt");
    assert_eq!(summary.items[2].detail, "Time inline");
    confirm_dialog_round_trip(&summary, false);
    assert_eq!(
        fs::read_to_string(dir.path().join(RELAY_FILE)).unwrap(),
        RELAY_SRC
    );
    drop((peer, proposal));

    // 2. Disk conflict -> ReviewError::Conflict, peer observes "conflict", no disk write.
    let (mut controller, peer, proposal) = open_relay_controller(&ws, relay_offer(), false);
    let job = controller.prepare(&ws).unwrap();
    let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
        .join()
        .unwrap()
        .unwrap();
    controller.finish(&ws, checked).unwrap();
    assert_eq!(
        controller.approve(&ws, "-- conflicting source\n").err(),
        Some(ReviewError::Conflict)
    );
    let outcome = proposal
        .outcome(|req| {
            let reply = peer.submit(req).unwrap();
            controller.adapter_mut().drain(&ws);
            reply.try_recv().unwrap()
        })
        .unwrap();
    assert_eq!(outcome["state"], "conflict");
    assert_eq!(outcome["written"], false);
    assert_eq!(
        fs::read_to_string(dir.path().join(RELAY_FILE)).unwrap(),
        RELAY_SRC
    );

    // 3. Stale peer (wide mount remeasures while picked mount stays identical) -> ReviewError::Stale.
    let (controller, _peer, _proposal) = open_relay_controller(&ws, relay_offer(), false);
    assert_eq!(
        drive_review(
            &mut ws,
            dir.path(),
            RELAY_FILE,
            controller,
            |job| job.run_inert(|_, _, _| Ok(())).map_err(ReviewError::from),
            ReviewDecision::MutatePeerThenApprove(Box::new(|ws| {
                ws.send(
                    RELAY_BASE,
                    RELAY_BASE,
                    Data::map([("pane", true.into()), ("width", 310_i64.into())]),
                );
                ws.send(
                    RELAY_BASE,
                    RELAY_BASE,
                    Data::map([("pane", true.into()), ("width", 320_i64.into())]),
                );
            })),
        )
        .err(),
        Some(ReviewError::Stale)
    );

    // 4. Approve apply -> commits, reloads, returns single-use inverse LayoutGrant.
    let (controller, _peer, _proposal) = open_relay_controller(&ws, relay_offer(), false);
    let (summary, inverse) = drive_review(
        &mut ws,
        dir.path(),
        RELAY_FILE,
        controller,
        |job| job.run_inert(|_, _, _| Ok(())).map_err(ReviewError::from),
        ReviewDecision::Approve,
    )
    .unwrap();
    confirm_dialog_round_trip(&summary, true);
    if !REVIEWED_WRITES {
        assert!(inverse.is_none());
        assert_eq!(
            fs::read_to_string(dir.path().join(RELAY_FILE)).unwrap(),
            RELAY_SRC
        );
        return;
    }
    let inverse = inverse.expect("apply returns inverse LayoutGrant");
    assert_ne!(
        fs::read_to_string(dir.path().join(RELAY_FILE)).unwrap(),
        RELAY_SRC
    );

    // 5. User does work after apply: types search "be" and selects Bea ("private-b").
    let search_change = find_search_change(ws.slot(RELAY_PICK).unwrap().view().unwrap()).unwrap();
    ws.send(RELAY_PICK, RELAY_PICK, Input::message(&search_change, "be"));
    let _ = ws.take_outbox();
    relay_publish(&mut ws, "private-b", "be");

    // 6. Selective undo restores exact bytes while keeping search "be" and selection "private-b".
    let (controller, _peer, _proposal) = open_relay_controller(&ws, inverse, true);
    let (undo_summary, next) = drive_review(
        &mut ws,
        dir.path(),
        RELAY_FILE,
        controller,
        |job| job.run_inert(|_, _, _| Ok(())).map_err(ReviewError::from),
        ReviewDecision::Approve,
    )
    .unwrap();
    assert!(next.is_none());
    assert_eq!(undo_summary.title, "Review undo");
    assert_eq!(undo_summary.items[0].detail, "Time inline");
    assert_eq!(
        fs::read_to_string(dir.path().join(RELAY_FILE)).unwrap(),
        RELAY_SRC
    );
    let live = format!("{:?}", ws.slot(RELAY_PICK).unwrap().view().unwrap());
    assert!(live.contains("\"be\""));
}

fn find_search_change(node: &Node) -> Option<Data> {
    match node {
        Node::Input(input) => input.change.clone(),
        Node::Stack(s) => s.children.iter().find_map(find_search_change),
        _ => None,
    }
}

#[test]
fn local_review_adapter_supports_conflict_stale_apply_and_undo() {
    let (dir, mut ws) = relay_project();
    let after = RELAY_SRC.replace(
        "local TIME_BELOW_MINIMUM = 0",
        "local TIME_BELOW_MINIMUM = 280",
    );
    let grants = [RELAY_PICK, RELAY_EDGE, RELAY_BASE]
        .map(relay_grant)
        .to_vec();
    let adapter = LocalReviewAdapter::new(
        "conversation-list",
        RELAY_SRC.into(),
        after.clone(),
        grants.clone(),
        "time_inline",
        0,
        280,
        false,
        relay_copy(),
    );
    let (summary, inverse) = drive_review(
        &mut ws,
        dir.path(),
        RELAY_FILE,
        ReviewController::new(adapter),
        |job| job.run_inert(|_, _, _| Ok(())),
        ReviewDecision::Approve,
    )
    .unwrap();
    assert_eq!(summary.items.len(), 3);
    if !REVIEWED_WRITES {
        assert!(inverse.is_none());
        assert_eq!(
            fs::read_to_string(dir.path().join(RELAY_FILE)).unwrap(),
            RELAY_SRC
        );
        return;
    }
    let inverse = inverse.expect("local inverse");
    assert_eq!(inverse.before, after);
    assert_eq!(inverse.after, RELAY_SRC);

    let undo_adapter = LocalReviewAdapter::new(
        inverse.component,
        inverse.before,
        inverse.after,
        grants,
        "time_inline",
        280,
        0,
        true,
        relay_copy(),
    );
    let (_, next) = drive_review(
        &mut ws,
        dir.path(),
        RELAY_FILE,
        ReviewController::new(undo_adapter),
        |job| job.run_inert(|_, _, _| Ok(())),
        ReviewDecision::Approve,
    )
    .unwrap();
    assert!(next.is_none());
    assert_eq!(
        fs::read_to_string(dir.path().join(RELAY_FILE)).unwrap(),
        RELAY_SRC
    );
}

#[test]
fn review_bridge_runs_window_callbacks_off_thread_without_blocking() {
    let (_dir, mut ws) = explorer_project();
    let (mut agent, mut bridge) = ReviewBridge::<u32>::connect();
    let (wake_tx, wake_rx) = mpsc::channel();
    agent.install(
        &mut ws,
        Arc::new(move || {
            let _ = wake_tx.send(());
        }),
    );
    let worker = thread::spawn(move || {
        bridge.call(|ws, count| {
            *count += 1;
            Ok((*count, ws.slot(FILES_GRANT.owner).is_some()))
        })
    });
    wake_rx.recv_timeout(WAIT).unwrap();
    agent.drain(&ws);
    assert_eq!(worker.join().unwrap(), Ok((1, true)));
}

#[test]
fn review_controller_enforces_monotonic_stages_and_local_conflict_stale() {
    let (_dir, mut ws) = relay_project();
    let after = RELAY_SRC.replace(
        "local TIME_BELOW_MINIMUM = 0",
        "local TIME_BELOW_MINIMUM = 280",
    );
    let grants = [RELAY_PICK, RELAY_EDGE, RELAY_BASE]
        .map(relay_grant)
        .to_vec();

    // Approve / written / loaded out of order are refused.
    let mut controller = ReviewController::new(LocalReviewAdapter::new(
        "conversation-list",
        RELAY_SRC.into(),
        after.clone(),
        grants.clone(),
        "time_inline",
        0,
        280,
        false,
        relay_copy(),
    ));
    assert_eq!(
        controller.approve(&ws, RELAY_SRC).err(),
        Some(ReviewError::Denied)
    );
    assert_eq!(controller.written().err(), Some(ReviewError::Denied));
    assert_eq!(controller.loaded(&ws).err(), Some(ReviewError::Denied));

    // Disk conflict closes the controller and returns Conflict.
    let job = controller.prepare(&ws).unwrap();
    assert_eq!(controller.prepare(&ws).err(), Some(ReviewError::Denied));
    let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
        .join()
        .unwrap()
        .unwrap();
    controller.finish(&ws, checked).unwrap();
    assert_eq!(
        controller.approve(&ws, "-- conflicting\n").err(),
        Some(ReviewError::Conflict)
    );
    assert_eq!(controller.stage(), ReviewStage::Closed);
    assert!(controller.summary().is_none());

    // Stale peer on LocalReviewAdapter returns Stale and closes.
    let mut controller = ReviewController::new(LocalReviewAdapter::new(
        "conversation-list",
        RELAY_SRC.into(),
        after,
        grants,
        "time_inline",
        0,
        280,
        false,
        relay_copy(),
    ));
    let job = controller.prepare(&ws).unwrap();
    let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
        .join()
        .unwrap()
        .unwrap();
    controller.finish(&ws, checked).unwrap();
    ws.send(
        RELAY_BASE,
        RELAY_BASE,
        Data::map([("pane", true.into()), ("width", 310_i64.into())]),
    );
    assert_eq!(
        controller.approve(&ws, RELAY_SRC).err(),
        Some(ReviewError::Stale)
    );
    assert_eq!(controller.stage(), ReviewStage::Closed);
}
