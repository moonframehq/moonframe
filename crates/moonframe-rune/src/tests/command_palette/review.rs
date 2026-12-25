//! Native field, reviewed file replacement and the production Rune watcher.
//! Only the test driver waits for publication and a watcher wake.
use crate::tests::command_palette::driver;

use {
    crate::{
        Ui, on_key, poll,
        tests::{FRAME, command_palette::press, settle},
        view, watch,
    },
    driver::{Change, Trial, flip, project, publish},
    moonframe_core::{
        Acting, ActionError, ActionPermission, ActionScope, Data, SHELL, SemanticAction, ViewAct,
        Workspace,
    },
    rune::{Env, Key, KeyEvent, Mods, Runtime},
    std::{
        path::Path,
        sync::{Arc, mpsc},
    },
};

const OWNER: &str = "shell/command-palette#demo";
const OPERATE: ActionScope<'_> = ActionScope {
    namespace: None,
    permission: ActionPermission::Operate,
};

#[derive(Clone, Copy, Debug)]
enum Phase {
    Initial,
    Applied,
    Reordered,
    Edited,
    Undone,
}

impl Phase {
    fn query(self) -> &'static str {
        match self {
            Self::Initial | Self::Applied | Self::Reordered => "run",
            Self::Edited | Self::Undone => "ru",
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Self::Initial => "Save first",
            Self::Applied => "Local · Unavailable: Save first",
            Self::Reordered | Self::Edited => "Local · Unavailable: Needs sync",
            Self::Undone => "Needs sync",
        }
    }
}

fn state(ws: &Workspace, owner: &str) -> Data {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.slot(owner).unwrap().state().unwrap().unwrap()
}

pub(super) fn receipts(ws: &Workspace, count: i64, last: &str) {
    let parent = state(ws, SHELL);
    assert_eq!(parent.get("count").and_then(Data::as_i64), Some(count));
    assert_eq!(parent.get("last"), Some(&Data::from(last)));
}

// The stored index can lag a reorder. Check the key bound to the current
// field without dispatching it. Only real Rune key events activate commands.
pub(super) fn cursor(window: &Runtime<Ui>, query: &str, id: &str, index: i64) {
    let ws = window.state.workspace();
    let child = state(&ws, OWNER);
    assert_eq!(child.get("query"), Some(&Data::from(query)));
    assert_eq!(child.get("cursor"), Some(&Data::from(id)));
    assert_eq!(child.get("cursor_action"), Some(&Data::from("demo.choose")));
    assert_eq!(child.get("highlighted").and_then(Data::as_i64), Some(index));

    let fields = window.state.fields.borrow();
    let field = &fields[&format!("{OWNER}:query")].edit;
    assert!(field.focused);
    assert_eq!(field.text, query);
    let tree = ws
        .view_tree(OWNER, &|name| name == OWNER, &|_, _| None)
        .unwrap();
    let input = tree.nodes.iter().find(|el| el.role == "textbox").unwrap();
    let Acting::FieldKey {
        msg: Some(msg),
        value,
        owner,
        to: None,
        ..
    } = ws
        .view_act(
            OWNER,
            &|name| name == OWNER,
            &input.reference,
            &ViewAct::Press("enter".into()),
        )
        .unwrap()
    else {
        panic!("missing local Return binding")
    };
    assert_eq!(owner, OWNER);
    assert_eq!(value, query);
    assert_eq!(
        msg,
        Data::map([
            ("msg", "run".into()),
            ("id", id.into()),
            ("action", "demo.choose".into())
        ])
    );
}

pub(super) fn disabled(ws: &Workspace, flipped: bool) {
    receipts(ws, 0, "");
    assert!(ws.view_actions(SHELL, OPERATE).unwrap().actions.is_empty());
    let catalog = ws.view_actions(OWNER, OPERATE).unwrap();
    let ids: Vec<_> = catalog
        .actions
        .iter()
        .map(|item| item.target.id.as_str())
        .collect();
    assert_eq!(
        ids,
        if flipped {
            ["b", "a"]
        } else {
            ["a", "b"]
        }
    );
    // A disabled command keeps its keyboard cursor without selection styling.
    assert!(catalog.actions.iter().all(|item| !item.selected));
    assert!(
        catalog
            .actions
            .iter()
            .all(|item| item.disabled == (item.target.id == "b"))
    );
    let target = SemanticAction {
        action: "demo.choose".into(),
        id: "b".into(),
    };
    assert_eq!(
        ws.checked_action_reference(OWNER, OPERATE, &target, &catalog.revision),
        Err(ActionError::Disabled)
    );
}

fn observe(window: &Runtime<Ui>, trial: &Trial, phase: Phase, stage: &str) -> usize {
    let query = phase.query();
    let index = match phase {
        Phase::Initial | Phase::Applied | Phase::Reordered => 2,
        Phase::Edited | Phase::Undone => 1,
    };
    cursor(window, query, "b", index);
    disabled(
        &window.state.workspace(),
        !matches!(phase, Phase::Initial | Phase::Applied),
    );
    let elements = window.elements();
    assert!(
        elements
            .iter()
            .any(|el| el.role == "textbox" && el.focused && !el.exiting)
    );
    let reasons: Vec<_> = elements
        .iter()
        .filter(|el| {
            el.opacity > 0.
                && el.visible[2] > 0.
                && el.visible[3] > 0.
                && el
                    .text
                    .as_deref()
                    .is_some_and(|s| s.contains("Save first") || s.contains("Needs sync"))
        })
        .collect();
    let [reason] = reasons.as_slice() else {
        panic!(
            "expected a single visible reason at {phase:?} {stage}, got {:?}",
            reasons.iter().map(|el| &el.text).collect::<Vec<_>>()
        )
    };
    assert!(!reason.exiting);
    assert_eq!(reason.text.as_deref(), Some(phase.detail()));
    let b = elements
        .iter()
        .find(|el| el.text.as_deref() == Some("Run B"))
        .unwrap();
    assert!(b.parent.is_some());
    assert_eq!(b.parent, reason.parent);
    assert_eq!(reason.visible, reason.rect);
    let [x, y, width, height] = reason.visible;
    // The CPU composition uses display coordinates. Run at 1x and count
    // glyph centers inside both the animated text box and their own clips.
    let mut inside = 0;
    let mut line = 0;
    for i in &window.instances {
        if !rune::compose::is_glyph(i) || i.fill[3] <= 0. {
            continue;
        }
        let [l, t, r, b] = i.clip;
        let [a, d, w, h] = i.rect;
        let (cx, cy) = (a + w / 2., d + h / 2.);
        // This row has no trailing shortcut or group tag.
        if cx >= x && (l..r).contains(&cx) && (t..b).contains(&cy) && (y..y + height).contains(&cy)
        {
            line += 1;
            inside += usize::from(cx < x + width);
        }
    }
    assert!(inside > 0);
    if stage == "settled" {
        assert_eq!(inside, line);
    }
    eprintln!(
        "palette_rune,{},{phase:?},{stage},{},{query},{index},b,{},true,0,{width:.2},{inside},{line}",
        trial.arm,
        window.stats.commits,
        phase.detail()
    );
    line
}

fn review(window: &mut Runtime<Ui>, root: &Path, trial: &Trial, change: Change) {
    let phase = match change {
        Change::Apply => Phase::Applied,
        Change::Undo => Phase::Undone,
    };
    let (post, wakes) = mpsc::channel();
    window.state.watching = Some(
        watch::watching(
            &window.state,
            Arc::new(move || {
                let _ = post.send(());
            }),
        )
        .unwrap(),
    );
    let revision = window
        .state
        .workspace()
        .view_actions(OWNER, OPERATE)
        .unwrap()
        .revision;
    publish(root, &window.state.workspace(), trial, change);
    window
        .state
        .watching
        .as_mut()
        .unwrap()
        .wait_and_stop(&wakes);
    let commits = window.stats.commits;
    window.frame(FRAME);
    assert_eq!(window.stats.commits, commits + 1);
    assert_ne!(
        window
            .state
            .workspace()
            .view_actions(OWNER, OPERATE)
            .unwrap()
            .revision,
        revision
    );
    // The text box animates. The full line should be composed immediately,
    // regardless of how this host shapes the string.
    let first = observe(window, trial, phase, "first");
    settle(window);
    assert_eq!(observe(window, trial, phase, "settled"), first);
    window.state.watching = None;
    press(window, Key::Enter);
    receipts(&window.state.workspace(), 0, "");
}

fn run(trial: Trial) {
    let dir = project(&trial.starter);
    let ui = Ui::open(dir.path().to_owned(), None);
    let mut window = Runtime::new(ui, view, (800., 600.), Env::new(true, 1.));
    window.on_key = Some(on_key);
    window.poll = Some(poll);
    settle(&mut window);
    for letter in ["r", "u", "n"] {
        press(&mut window, Key::Text(letter.into()));
    }
    cursor(&window, "run", "a", 1);
    press(&mut window, Key::Down);
    cursor(&window, "run", "b", 2);
    press(&mut window, Key::Enter);
    observe(&window, &trial, Phase::Initial, "settled");
    review(&mut window, dir.path(), &trial, Change::Apply);
    window.update(|ui, _| flip(&mut ui.workspace_mut()));
    settle(&mut window);
    observe(&window, &trial, Phase::Reordered, "settled");
    press(&mut window, Key::Backspace);
    observe(&window, &trial, Phase::Edited, "settled");
    review(&mut window, dir.path(), &trial, Change::Undo);
    press(&mut window, Key::Down);
    cursor(&window, "ru", "a", 2);
    receipts(&window.state.workspace(), 0, "");
    window.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    // Rune queues the key until the next frame.
    receipts(&window.state.workspace(), 0, "");
    window.frame(FRAME);
    receipts(&window.state.workspace(), 1, "a");
    settle(&mut window);
    receipts(&window.state.workspace(), 1, "a");
}

#[test]
fn ordinary() {
    run(Trial::ordinary());
}

#[test]
fn declarative() {
    run(Trial::declarative());
}
