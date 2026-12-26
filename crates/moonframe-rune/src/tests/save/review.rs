//! Check the watched main runtime and the first commit in the separate
//! DevTools window. The two windows share the same live workspace.
#[path = "../../../../moonframe/src/e2e/devtools_save/fixture.rs"]
mod fixture;

use {
    crate::{
        Ui,
        tests::{
            FRAME,
            save::{Inspector, ORIGINAL, deliver, editor, open_project, reload::toolbox},
        },
        watch,
    },
    fixture::{Case, HINT},
    moonframe_core::DEVTOOLS,
    rune::{El, Runtime},
    std::{
        fs,
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

const WAIT: Duration = Duration::from_secs(5);

// ElementInfo has no weight field. Retain the font argument as trace
// metadata on just the one actual text element, without changing its key.
pub(crate) fn trace(element: El, owner: &str, text: &str, weight: f32) -> El {
    if owner == DEVTOOLS && text == HINT {
        element.trace_name(match weight {
            400. => "400",
            600. => "600",
            700. => "700",
            _ => "other",
        })
    } else {
        element
    }
}

fn visible(side: &Runtime<Ui>, weight: &str) -> [f32; 4] {
    let elements = side.elements();
    let mut hints = elements.iter().filter(|e| e.text.as_deref() == Some(HINT));
    let hint = hints.next().unwrap();
    assert!(hints.next().is_none());
    assert_eq!(hint.trace_name, Some(weight));
    assert!(!hint.exiting && hint.opacity > 0.);
    assert!(hint.visible[2] > 0. && hint.visible[3] > 0.);
    hint.visible
}

fn run(case: Case) {
    let tools = fixture::staged(toolbox());
    let root = tools.path();
    let project = tempfile::tempdir().unwrap();
    fs::write(project.path().join("main.luau"), ORIGINAL).unwrap();
    let project = fixture::staged(project);
    let (post, files) = mpsc::channel();
    let (mut main, mut side) = open_project(&project, root, move |done| post.send(done).unwrap());
    deliver(&mut main, &mut side, files.recv_timeout(WAIT).unwrap());
    let mut reviews = None;
    let mut inspector = Inspector::configured(&mut main.state, files, |agent| {
        let (agent, pending) = fixture::configure(agent);
        reviews = Some(pending);
        agent
    });
    inspector.pick(&mut main);
    inspector.check(&mut main, &side, "clean");
    fixture::loaded(&main.state.workspace(), root, None);
    visible(&side, "400");
    fixture::propose(&inspector.query, |request| {
        inspector.ask(&mut main, request)
    });
    let result = fixture::approve(reviews.unwrap().try_recv().unwrap(), root);
    assert!(!main.update_if(inspector.wakes.recv_timeout(WAIT).unwrap()));
    let patch = result.try_recv().unwrap().unwrap();

    let (post, wakes) = mpsc::channel();
    main.state.watching = Some(
        watch::watching(
            &main.state,
            Arc::new(move || {
                let _ = post.send(Instant::now());
            }),
        )
        .unwrap(),
    );
    let receipt = fixture::commit(root, patch, case);
    fixture::loaded(&main.state.workspace(), root, None);
    if case == Case::Denied {
        visible(&side, "400");
        eprintln!(
            "review_rune_us,Denied,{:?},{}",
            receipt.result,
            (receipt.received - receipt.start).as_micros()
        );
        return;
    }
    let event = wakes.recv_timeout(WAIT).unwrap();
    assert!(event >= receipt.start);
    let deadline = Instant::now() + WAIT;
    while !main.state.watching.as_ref().unwrap().full_pending() {
        wakes
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
    }
    // A duplicate event holding the queue would put the reload off a frame.
    main.state.watching.as_mut().unwrap().stop();
    let before = (main.stats.commits, side.stats.commits);
    let begin = Instant::now();
    main.frame(FRAME);
    let reloaded = Instant::now();
    assert_eq!(main.stats.commits, before.0 + 1);
    fixture::loaded(&main.state.workspace(), root, case.weight());
    visible(&side, "400");
    side.frame(FRAME);
    let observed = Instant::now();
    assert_eq!(side.stats.commits, before.1 + 1);
    let weight = if case == Case::Approved {
        "600"
    } else {
        "700"
    };
    let bounds = visible(&side, weight);
    editor(&side, ORIGINAL);
    inspector.check(&mut main, &side, "clean");
    let us = |at: Instant| (at - receipt.start).as_micros();
    eprintln!(
        "review_rune_us,{case:?},{:?},{},{},{},{},{},{},{weight},{bounds:?}",
        receipt.result,
        us(receipt.received),
        us(event),
        us(begin),
        us(reloaded),
        us(observed),
        before.1 + 1
    );
}

#[test]
fn approved() {
    run(Case::Approved);
}

#[test]
fn conflict() {
    run(Case::Conflict);
}

#[test]
fn denied() {
    run(Case::Denied);
}

#[test]
fn replaced() {
    run(Case::Replaced);
}
