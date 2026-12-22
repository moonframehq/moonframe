//! Post-review focus return in Rune: clicking review buttons (`Reject`,
//! `Approve`, `Undo`) and reloading the edited component keeps keyboard focus
//! in the active draft field so typing continues without an extra click.

use {
    crate::{
        Ui, on_key, poll,
        tests::{FRAME, click_at, open, rect_of, settle, shows},
        watch,
    },
    rune::{Key, KeyEvent, Mods, Runtime},
    std::{
        fs,
        path::Path,
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

const COMP_BEFORE: &str = r#"return component {
    build = function(props)
        local p = props or {}
        return ui.row {
            ui.text { p.title or "" },
            ui.text { p.detail or "" },
        }
    end,
}
"#;

const COMP_AFTER: &str = r#"return component {
    build = function(props)
        local p = props or {}
        return ui.column {
            ui.text { p.title or "" },
            ui.text { (p.detail or "") .. " (stacked)" },
        }
    end,
}
"#;

const SHELL: &str = r#"local row = use "message-line"
return mod {
    init = function(saved)
        return saved or { draft = "", stage = "idle", rejected = 0, applied = 0, undone = 0 }
    end,
    update = function(state, msg)
        if type(msg) == "table" and msg.msg == "draft" then
            state.draft = msg.value
        elseif msg == "reject" then
            state.stage = "rejected"
            state.rejected += 1
        elseif msg == "approve" then
            state.stage = "applied"
            state.applied += 1
        elseif msg == "undo" then
            state.stage = "undone"
            state.undone += 1
        end
    end,
    view = function(state)
        return ui.column {
            grow = true,
            gap = "small",
            row { title = "Friday release", detail = "9:42" },
            ui.text { "stage:" .. state.stage .. " draft:" .. state.draft },
            ui.row {
                gap = "small",
                ui.button { "Reject", msg = "reject" },
                ui.button { "Approve", msg = "approve" },
                ui.button { "Undo", msg = "undo" },
            },
            ui.input {
                id = "draft",
                multiline = true,
                value = state.draft,
                change = "draft",
                placeholder = "Write a reply",
            },
            ui.column {
                grow = true,
                ui.text { "empty-region" },
            },
        }
    end,
}
"#;

fn type_text(window: &mut Runtime<Ui>, text: &str) {
    for ch in text.chars() {
        window.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::default(),
        });
        settle(window);
    }
}

fn draft_focused(window: &Runtime<Ui>) -> bool {
    window
        .elements()
        .iter()
        .any(|el| el.role == "textbox" && el.focused && !el.exiting)
}

fn click_button(window: &mut Runtime<Ui>, label: &str) {
    let rect = rect_of(window, |el| el.text.as_deref() == Some(label));
    click_at(window, rect);
}

fn wait_reload(
    window: &mut Runtime<Ui>,
    wakes: &mpsc::Receiver<Instant>,
    start: Instant,
    ready: impl Fn(&Runtime<Ui>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "timed out waiting for watcher reload");
        let wake = wakes.recv_timeout(left).unwrap();
        if wake < start {
            continue;
        }
        window.frame(FRAME);
        settle(window);
        if ready(window) {
            return;
        }
    }
}

fn stage_project(root: &Path) {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    fs::create_dir_all(root.join("components")).unwrap();
    fs::write(root.join("main.luau"), SHELL).unwrap();
    fs::copy(app.join("style.luau"), root.join("style.luau")).unwrap();
    fs::write(root.join("components/message-line.luau"), COMP_BEFORE).unwrap();
}

#[test]
fn review_decisions_and_reload_keep_draft_focus_for_immediate_typing() {
    let stage = tempfile::tempdir().unwrap();
    stage_project(stage.path());
    let host = tempfile::tempdir().unwrap();
    let root = host.path().join("app");
    fs::rename(stage.path(), &root).unwrap();

    let mut window = open(&root);
    window.poll = Some(poll);
    window.on_key = Some(on_key);
    let (post, wakes) = mpsc::channel();
    window.state.watching = Some(
        watch::watch_edits(
            &window.state,
            Arc::new(move || {
                let _ = post.send(Instant::now());
            }),
            false,
        )
        .unwrap(),
    );

    // Focus draft and type initial text.
    assert!(
        window.state.workspace().problems().is_empty(),
        "{:?}",
        window.state.workspace().problems()
    );
    let field = rect_of(&window, |el| el.role == "textbox");
    click_at(&mut window, field);
    assert!(draft_focused(&window));
    type_text(&mut window, "bc");
    assert!(shows(&window, "stage:idle draft:bc"));

    // 1. Reject decision: typing immediately reaches draft without refocusing.
    click_button(&mut window, "Reject");
    assert!(
        draft_focused(&window),
        "Reject button must preserve draft focus"
    );
    type_text(&mut window, "d");
    assert!(shows(&window, "stage:rejected draft:bcd"));

    // 2. Approve decision + real component file edit & watcher reload.
    click_button(&mut window, "Approve");
    assert!(
        draft_focused(&window),
        "Approve button must preserve draft focus"
    );
    let apply_start = Instant::now();
    fs::write(root.join("components/message-line.luau"), COMP_AFTER).unwrap();
    wait_reload(&mut window, &wakes, apply_start, |w| {
        shows(w, "9:42 (stacked)")
    });
    assert!(
        draft_focused(&window),
        "component reload after Approve must keep draft focus"
    );
    type_text(&mut window, "g");
    assert!(shows(&window, "stage:applied draft:bcdg"));

    // 3. Undo decision + restore original component & watcher reload.
    click_button(&mut window, "Undo");
    assert!(
        draft_focused(&window),
        "Undo button must preserve draft focus"
    );
    let undo_start = Instant::now();
    fs::write(root.join("components/message-line.luau"), COMP_BEFORE).unwrap();
    wait_reload(&mut window, &wakes, undo_start, |w| {
        shows(w, "9:42") && !shows(w, "9:42 (stacked)")
    });
    assert!(
        draft_focused(&window),
        "component reload after Undo must keep draft focus"
    );
    type_text(&mut window, "b");
    assert!(shows(&window, "stage:undone draft:bcdgb"));

    // 4. Clicking non-button background still blurs the draft normally.
    let background = rect_of(&window, |el| el.text.as_deref() == Some("empty-region"));
    click_at(&mut window, background);
    assert!(
        !draft_focused(&window),
        "clicking background should still blur the draft"
    );

    window.state.watching = None;
}
