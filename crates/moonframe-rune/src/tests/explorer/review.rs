//! The two authored Files changes, published and undone under a real Rune watcher.
#[path = "../../../../moonframe/src/e2e/files_review.rs"]
mod files_review;

use {
    crate::{
        Ui, on_key, poll,
        tests::{
            FRAME, click_at,
            explorer::{OWNER, open_panes, pane_allocation, panes_project},
            rect_of, settle,
        },
        watch,
    },
    files_review::Trial,
    moonframe_core::{ActionPermission, ActionScope, Data, SHELL, SemanticAction},
    rune::{Key, KeyEvent, Mods, Runtime},
    std::{
        fs,
        path::Path,
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

#[derive(Clone, Copy)]
struct Input {
    cursor: bool,
    scroll: f32,
}

const SELECTED: Input = Input {
    cursor: false,
    scroll: 12.,
};
const NEWER: Input = Input {
    cursor: true,
    scroll: 16.,
};

fn press(window: &mut Runtime<Ui>, key: Key) {
    window.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(window);
}

fn resize(window: &mut Runtime<Ui>, width: i64) {
    window.update(|ui, _| ui.send(SHELL, SHELL, Data::Integer(width)));
    window.frame(FRAME);
}

// The submissions predate declared selection predicates. Check both the
// semantic row and the independent selection and cursor stored by Files.
fn observe(window: &Runtime<Ui>, arm: &str, phase: &str, width: i64, input: Input) -> bool {
    let Input { cursor, scroll } = input;
    let ws = window.state.workspace();
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let state = ws.slot(OWNER).unwrap().state().unwrap().unwrap();
    assert_eq!(state.get("selected"), Some(&Data::from("src/main.rs")));
    assert_eq!(state.get("selectedRoot"), Some(&Data::from("/sample")));
    assert_eq!(state.get("cursor"), cursor.then_some(&Data::Integer(2)));
    let row = ws
        .query_action(
            OWNER,
            ActionScope {
                permission: ActionPermission::Read,
                namespace: None,
            },
            &SemanticAction {
                action: "explorer.select".into(),
                id: "/sample/src/main.rs".into(),
            },
        )
        .unwrap();
    assert!(row.item.selected);

    let elements = window.elements();
    let allocated = pane_allocation(&elements, width);
    if phase != "resize-first" {
        assert_eq!(allocated, width as f32);
    }
    let visible =
        |el: &rune::ElementInfo| el.opacity > 0. && el.visible[2] > 0. && el.visible[3] > 0.;
    assert!(elements.iter().any(|el| el.role == "textbox"
        && el.focused
        && el.rect[0] < allocated
        && !el.exiting
        && visible(el)));
    let name = elements
        .iter()
        .find(|el| el.text.as_deref() == Some("main.rs") && !el.exiting && visible(el))
        .unwrap();
    assert!(name.rect[0] < allocated);
    assert_eq!(name.scrolled[1], scroll);

    // A removed label can still be visible while it fades out. Keep that
    // distinct from an active label in the new layout.
    let mut labels = elements
        .iter()
        .filter(|el| el.text.as_deref() == Some("12 KB"));
    let label = labels.next();
    assert!(labels.next().is_none());
    if let Some(label) = label {
        assert_eq!(label.parent, name.parent);
        assert!(visible(label));
    }
    let exiting = label.is_some_and(|el| el.exiting);
    let opacity = label.map_or(0., |el| el.opacity);
    let active = label.is_some() && !exiting;
    if phase.ends_with("-settled") {
        assert!(!exiting);
    }
    assert_eq!(
        elements
            .iter()
            .any(|el| el.text.as_deref() == Some("0 B") && !el.exiting && visible(el)),
        active
    );
    eprintln!(
        "files-joined,Rune,{arm},{phase},{width},{allocated},{},{cursor},{scroll},{active},{exiting},{opacity}",
        row.revision
    );
    active
}

// Only the headless driver waits. Each publication gets a fresh subscription
// so an extra callback from the apply cannot stand in for the undo.
fn publish(
    window: &mut Runtime<Ui>,
    arm: &str,
    change: &str,
    input: Input,
    trial: &Trial,
    root: &Path,
) {
    let undo = change == "undo";
    let (post, wakes) = mpsc::channel();
    window.state.watching = Some(
        watch::watch_edits(
            &window.state,
            Arc::new(move || {
                let _ = post.send(Instant::now());
            }),
            trial.single_mod,
        )
        .unwrap(),
    );
    let draws = files_review::Draws::read(&window.state.workspace());
    let start = Instant::now();
    let source = if undo {
        trial.undo(root, &window.state.workspace());
        trial.starter()
    } else {
        trial.apply(root, &window.state.workspace());
        trial.candidate()
    };
    let returned = Instant::now();
    let watching = window.state.watching.as_mut().unwrap();
    // Wakes queue independently of the latest source. A wake from before
    // the save may still be in the channel when its replacement is ready.
    let deadline = returned + Duration::from_secs(5);
    let wake = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "timed out waiting for the reviewed edit");
        let wake = wakes.recv_timeout(left).unwrap();
        if wake >= start && watching.source_pending(source) {
            break wake;
        }
    };
    watching.stop();
    let commits = window.stats.commits;
    let begin = Instant::now();
    window.frame(FRAME);
    let first = Instant::now();
    assert_eq!(window.stats.commits, commits + 1);
    let sizes = observe(window, arm, &format!("{change}-first"), 239, input);
    let settling = Instant::now();
    settle(window);
    let settled = Instant::now();
    assert_eq!(
        observe(window, arm, &format!("{change}-settled"), 239, input),
        undo
    );
    eprintln!(
        "files-joined-ns,Rune,{arm},{change},{},{},{},{},{},{}",
        (returned - start).as_nanos(),
        (wake - start).as_nanos(),
        (begin - start).as_nanos(),
        (first - start).as_nanos(),
        (settled - start).as_nanos(),
        (settled - settling).as_nanos()
    );
    draws.check(&window.state.workspace(), trial.single_mod);
    assert_eq!(sizes, undo);
    window.state.watching = None;
}

fn run(arm: &str, trial: Trial) {
    // Keep setup writes outside the watched path, including on FSEvents.
    let stage = panes_project(trial.starter());
    let project = tempfile::tempdir().unwrap();
    let root = project.path().join("app");
    fs::rename(stage.path(), &root).unwrap();
    let mut window = open_panes(&root);
    window.poll = Some(poll);
    window.on_key = Some(on_key);
    resize(&mut window, 239);
    settle(&mut window);
    let field = rect_of(&window, |el| el.role == "textbox" && el.rect[0] < 200.);
    click_at(&mut window, field);
    for key in [Key::Down, Key::Down, Key::Enter] {
        press(&mut window, key);
    }
    // Keep the second row visible while proving a nonzero scroll survives.
    window.wheel(100., 180., -SELECTED.scroll);
    settle(&mut window);
    assert!(observe(&window, arm, "starter", 239, SELECTED));
    publish(&mut window, arm, "apply", SELECTED, &trial, &root);
    for width in [240, 241, 239] {
        resize(&mut window, width);
        observe(&window, arm, "resize-first", width, SELECTED);
        settle(&mut window);
        assert_eq!(
            observe(&window, arm, "resize-settled", width, SELECTED),
            width >= 240
        );
    }

    // Newer input on the same file must survive the separately reviewed undo.
    press(&mut window, Key::Down);
    press(&mut window, Key::Down);
    // Down revealed row one at the top. Scroll again to a different offset.
    window.wheel(100., 180., -NEWER.scroll);
    settle(&mut window);
    assert!(!observe(&window, arm, "newer", 239, NEWER));
    publish(&mut window, arm, "undo", NEWER, &trial, &root);
    press(&mut window, Key::Escape);
    assert!(observe(&window, arm, "escape", 239, Input {
        cursor: false,
        ..NEWER
    }));
}

#[test]
fn ordinary() {
    run("ordinary", Trial::ordinary());
}

#[test]
fn declarative() {
    run("declarative", Trial::declarative());
}

#[test]
fn module_watcher() {
    run("incremental", Trial::ordinary().incremental());
}
