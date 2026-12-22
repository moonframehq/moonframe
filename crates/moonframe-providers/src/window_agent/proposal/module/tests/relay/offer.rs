//! The client learns the site from the private connection. Only this
//! test host knows the fixture, component source and live row.
use {
    crate::{
        source_files::commit_reviewed,
        window_agent::{
            AgentClient, client,
            proposal::{
                layout::{LayoutGrant, LayoutPick, LayoutSession},
                module::tests::relay::{
                    BASE, EDGE, FILE, NAME, ORIGINAL, PICK, assert_inert, assert_layout,
                    change_work, grant, measure, nodes, project,
                },
            },
        },
    },
    moonframe_core::{CaptureError, CaptureGrant, Node, Workspace},
    serde_json::{Value, json},
    std::{fs, path::Path, sync::Arc, thread, time::Duration},
};

const INTENT: &str = "Move time below the name under 280 points";

fn offer() -> LayoutGrant {
    LayoutGrant::new(
        NAME,
        ORIGINAL,
        "time_inline",
        "TIME_BELOW_MINIMUM",
        0,
        280,
        INTENT,
    )
    .unwrap()
}

fn picked<'a>(ws: &'a Workspace, owner: &str) -> &'a Node {
    nodes(ws.slot(owner).unwrap().view().unwrap())
        .into_iter()
        .find(|n| n.has_public_layout())
        .unwrap()
}

fn open(ws: &Workspace, permission: LayoutGrant) -> (LayoutSession, AgentClient) {
    let revision = ws.component_revision(PICK, grant(PICK)).unwrap();
    let row = picked(ws, PICK);
    assert!(row.semantic_action().is_none());
    LayoutSession::open(
        ws,
        LayoutPick {
            owner: PICK,
            revision: &revision,
            row,
        },
        &[PICK, EDGE, BASE].map(grant),
        permission,
        Arc::new(|| {}),
    )
    .unwrap()
}

fn exchange<'a>(
    ws: &'a Workspace,
    session: &'a mut LayoutSession,
    client: &'a AgentClient,
) -> impl FnMut(Value) -> Value + 'a {
    move |request| {
        let response = client.submit(request.clone()).unwrap();
        session.drain(ws);
        let reply = response.try_recv().unwrap();
        for value in [&request, &reply] {
            let body = value.to_string();
            for private in [
                "private-",
                "Example",
                "Bea",
                "9:41",
                "9:42",
                "sidebar",
                "relay",
                "main.luau",
                NAME,
                "TIME_BELOW_MINIMUM",
                "select_chat",
                "\"owner\"",
                "\"id\"",
                "\"action\"",
                "\"line\"",
                "\"path\"",
                "\"source\"",
            ] {
                assert!(!body.contains(private), "private field in exchange");
            }
        }
        reply
    }
}

fn round_trip(
    ws: &mut Workspace,
    root: &Path,
    permission: LayoutGrant,
    undo: bool,
) -> Option<LayoutGrant> {
    let (mut session, peer) = open(ws, permission);
    let send = exchange(ws, &mut session, &peer);
    let proposal = if undo {
        client::undo(send)
    } else {
        client::propose(INTENT, send)
    }
    .unwrap();
    assert_eq!(proposal.description["action_permission"], "none");
    assert_eq!(proposal.description["scope"], "picked_layout");
    let layout = &proposal.explanation["declared"]["layout"];
    println!(
        "layout_discovery {}",
        json!({
            "scope":proposal.description["scope"],
            "offer":proposal.description["edit_site"],
            "permission":proposal.picked["permission"],
            "layout":layout,
        })
    );
    assert_eq!(layout["feature"], "time_inline");
    assert_eq!(layout["width"].as_f64(), Some(260.0));
    assert_eq!(layout["shown"], !undo);
    assert_eq!(
        proposal.outcome(exchange(ws, &mut session, &peer)).unwrap()["state"],
        "queued"
    );
    let job = session.prepare(ws).unwrap();
    let checked = thread::spawn(move || {
        job.run_inert(|index, _, new| {
            if index == 0 {
                assert_layout(
                    new,
                    260,
                    if undo {
                        0
                    } else {
                        280
                    },
                    undo,
                );
            }
            Ok(())
        })
    })
    .join()
    .unwrap()
    .unwrap();
    let preview = session.finish(ws, checked).unwrap();
    assert_inert(preview.inert_view(0).unwrap());
    let isolated = preview.take_inert_workspace(ws, 0).unwrap();
    assert_layout(
        isolated.shell().view().unwrap(),
        260,
        if undo {
            0
        } else {
            280
        },
        undo,
    );
    let source = fs::read_to_string(root.join(FILE)).unwrap();
    let patch = session.approve(ws, &source).unwrap();
    assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), source);
    let receipt = commit_reviewed(
        root.canonicalize().unwrap(),
        "component:conversation-list",
        patch,
        || {},
    )
    .unwrap();
    assert_eq!(
        receipt.recv_timeout(Duration::from_secs(5)).unwrap(),
        Ok(())
    );
    session.written().unwrap();
    assert_eq!(
        proposal.outcome(exchange(ws, &mut session, &peer)).unwrap()["state"],
        "written"
    );
    ws.reload();
    let inverse = session.loaded(ws).unwrap();
    let loaded = proposal.outcome(exchange(ws, &mut session, &peer)).unwrap();
    assert_eq!(loaded["state"], "loaded");
    assert_eq!(loaded["presentation"], "unsupported");
    assert_layout(
        ws.slot(PICK).unwrap().view().unwrap(),
        260,
        if undo {
            0
        } else {
            280
        },
        undo,
    );
    println!(
        "layout_offer undo={undo} action_permission=none feature=time_inline width=260 queued=true checked=true written=true loaded=true private_fields=absent"
    );
    inverse
}

#[test]
fn exact_public_request_is_opt_in_and_does_not_replace_the_receipt_intent() {
    let (_dir, ws) = project();
    let request = "Keep time visible";
    for invalid in ["", " title", "a\nb", &"x".repeat(97)] {
        assert!(offer().with_request(invalid).is_err());
    }
    let (mut session, peer) = open(&ws, offer());
    assert!(matches!(
        client::propose(request, exchange(&ws, &mut session, &peer)),
        Err(client::Error::NoMatch)
    ));
    let grant = offer().with_request(request).unwrap();
    let (mut session, peer) = open(&ws, grant);
    for unmatched in [
        "Keep time",
        "Keep  time visible",
        "Keep time visible please",
    ] {
        assert!(matches!(
            client::propose(unmatched, exchange(&ws, &mut session, &peer)),
            Err(client::Error::NoMatch)
        ));
    }
    let proposal =
        client::propose(" KEEP time visible ", exchange(&ws, &mut session, &peer)).unwrap();
    let site = &proposal.description["edit_site"];
    assert_eq!(site["request"], request);
    assert_eq!(site["intents"]["threshold"], INTENT);
    let job = session.prepare(&ws).unwrap();
    let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
        .join()
        .unwrap()
        .unwrap();
    let preview = session.finish(&ws, checked).unwrap();
    preview.take_inert_workspace(&ws, 1).unwrap();
    assert_eq!(
        preview.take_all_inert_workspaces(&ws).err(),
        Some(CaptureError::Missing)
    );
    assert!(preview.inert_view(0).is_some());
}

#[test]
fn fresh_clients_discover_request_and_verify_both_directions() {
    let (dir, mut ws) = project();
    let inverse = round_trip(&mut ws, dir.path(), offer(), false).unwrap();
    change_work(&mut ws);
    assert!(round_trip(&mut ws, dir.path(), inverse, true).is_none());
    assert_eq!(fs::read_to_string(dir.path().join(FILE)).unwrap(), ORIGINAL);
}

#[test]
fn only_a_current_private_row_and_fully_granted_consumers_can_offer() {
    let (_dir, mut ws) = project();
    let rev = ws.component_revision(PICK, grant(PICK)).unwrap();
    let request = |owner: &str, revision: &str, row: &Node, grants: &[CaptureGrant<'static>]| {
        LayoutSession::open(
            &ws,
            LayoutPick {
                owner,
                revision,
                row,
            },
            grants,
            offer(),
            Arc::new(|| {}),
        )
        .err()
    };
    let all = [PICK, EDGE, BASE].map(grant);
    let row = picked(&ws, PICK);
    assert_eq!(
        request(PICK, &rev, &row.clone(), &all),
        Some(CaptureError::Denied)
    );
    let (_foreign_dir, foreign) = project();
    assert_eq!(row, picked(&foreign, PICK));
    assert_eq!(
        request(PICK, &rev, picked(&foreign, PICK), &all),
        Some(CaptureError::Denied)
    );
    assert_eq!(
        request(PICK, &rev, ws.slot(PICK).unwrap().view().unwrap(), &all),
        Some(CaptureError::Denied)
    );
    assert_eq!(
        request(PICK, &rev, row, &all[..2]),
        Some(CaptureError::Denied)
    );
    assert_eq!(request(PICK, "old", row, &all), Some(CaptureError::Stale));
    for owner in [BASE, EDGE] {
        let current = ws.component_revision(owner, grant(owner)).unwrap();
        assert_eq!(
            request(owner, &current, picked(&ws, owner), &all),
            Some(CaptureError::Denied)
        );
    }
    let (mut session, peer) = open(&ws, offer());
    measure(&mut ws, 310);
    assert!(matches!(
        client::propose(INTENT, exchange(&ws, &mut session, &peer)),
        Err(client::Error::Stale)
    ));
}

#[test]
fn no_peer_authority_or_reuse_and_stale_approval_is_terminal() {
    let (dir, mut ws) = project();
    let (mut session, peer) = open(&ws, offer());
    let rev = ws.component_revision(PICK, grant(PICK)).unwrap();
    for method in [
        "approve",
        "invoke",
        "preview",
        "propose_site_undo",
        "write",
        "inert_view",
    ] {
        let reply = exchange(&ws, &mut session, &peer)(json!({"method":method,"revision":rev}));
        assert_eq!(reply["error"]["code"], "denied");
    }
    assert!(
        peer.submit(json!({"method":"propose_site","revision":rev,"change":"arbitrary"}))
            .is_err()
    );
    assert!(matches!(
        client::propose("different", exchange(&ws, &mut session, &peer)),
        Err(client::Error::NoMatch)
    ));
    assert!(client::undo(exchange(&ws, &mut session, &peer)).is_err());
    let proposal = client::propose(INTENT, exchange(&ws, &mut session, &peer)).unwrap();
    assert!(client::propose(INTENT, exchange(&ws, &mut session, &peer)).is_err());
    let job = session.prepare(&ws).unwrap();
    let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
        .join()
        .unwrap()
        .unwrap();
    session.finish(&ws, checked).unwrap();
    measure(&mut ws, 310);
    assert_eq!(
        session.approve(&ws, ORIGINAL).err(),
        Some(CaptureError::Stale)
    );
    assert_eq!(
        proposal
            .outcome(exchange(&ws, &mut session, &peer))
            .unwrap()["state"],
        "denied"
    );
    assert_eq!(
        session.approve(&ws, ORIGINAL).err(),
        Some(CaptureError::Denied)
    );
    assert_eq!(fs::read_to_string(dir.path().join(FILE)).unwrap(), ORIGINAL);
}

#[test]
fn rejection_and_disconnect_cannot_approve_a_checked_job() {
    let (_dir, ws) = project();
    let (mut session, peer) = open(&ws, offer());
    let proposal = client::propose(INTENT, exchange(&ws, &mut session, &peer)).unwrap();
    let job = session.prepare(&ws).unwrap();
    let rejected = thread::spawn(move || job.run_inert(|_, _, _| Err(CaptureError::Denied)))
        .join()
        .unwrap();
    assert_eq!(rejected.err(), Some(CaptureError::Denied));
    session.reject();
    assert_eq!(
        proposal
            .outcome(exchange(&ws, &mut session, &peer))
            .unwrap()["state"],
        "denied"
    );
    assert_eq!(
        session.approve(&ws, ORIGINAL).err(),
        Some(CaptureError::Denied)
    );

    let (mut session, peer) = open(&ws, offer());
    client::propose(INTENT, exchange(&ws, &mut session, &peer)).unwrap();
    let job = session.prepare(&ws).unwrap();
    let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
        .join()
        .unwrap()
        .unwrap();
    session.finish(&ws, checked).unwrap();
    drop(peer);
    assert_eq!(
        session.approve(&ws, ORIGINAL).err(),
        Some(CaptureError::Denied)
    );
}

#[test]
fn publication_alone_cannot_issue_undo_for_a_displaced_file() {
    let (dir, mut ws) = project();
    let (mut session, peer) = open(&ws, offer());
    client::propose(INTENT, exchange(&ws, &mut session, &peer)).unwrap();
    let job = session.prepare(&ws).unwrap();
    let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
        .join()
        .unwrap()
        .unwrap();
    session.finish(&ws, checked).unwrap();
    let patch = session.approve(&ws, ORIGINAL).unwrap();
    let receipt = commit_reviewed(
        dir.path().canonicalize().unwrap(),
        "component:conversation-list",
        patch,
        || {},
    )
    .unwrap();
    receipt
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();
    session.written().unwrap();
    let file = dir.path().join(FILE);
    let competing = format!("{}\n", fs::read_to_string(&file).unwrap());
    fs::write(&file, &competing).unwrap();
    ws.reload();
    assert_eq!(session.loaded(&ws).err(), Some(CaptureError::Stale));
    assert_eq!(fs::read_to_string(file).unwrap(), competing);
}
