//! A chat's window beside the chat in Simple (`chat-stage`): one wider than
//! its pane is cut there, and is never drawn or clicked over the chat. What
//! the cut costs a frame, in release:
//!
//!   cargo test --release -p moonframe --lib e2e::simple_window_pane -- --ignored --nocapture

use super::{simple_drag::open_simple_with, *};

/// A stage 660 wide, whose window has a button 600 wide in what the chat
/// leaves it. `panes` are the window's other views that show beside its own.
fn open<'a>(cx: &'a mut TestAppContext, panes: &str) -> Window<'a> {
    let mut window = open_simple_with(
        cx,
        &format!(
            "local chat_stage = use 'chat-stage'
            return mod {{ init = function() return {{ log = '' }} end,
                view = function(state, app) return shell(state, ui.row {{ width = 660, height = 400,
                    chat_stage {{ id = 'stage', app = {{ window = {{ width = 660, height = 440 }} }}, n = 1, mod = 'wide',
                        talk = ui.column {{ class = 'talk', grow = true, ui.text 'The chat' }},
                        there = true, shown = true, panes = {{ {panes} }},
                        place = {{ small = true, width = 280 }}, taken = {{ width = 0, height = 0, wanted = 0 }},
                        roomy = {{ width = 660, height = 440 }}, chat = {{ width = 660, height = 440 }} }} }}) end }}"
        ),
    );
    let root = window._folder.path().to_owned();
    let simple = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/simple");
    std::fs::copy(simple.join("style.luau"), root.join("style.luau")).unwrap();
    let folder = root.join("mods/wide");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("main.luau"),
        "return mod { init = function() return { hits = 0 } end,
            update = function(state) state.hits += 1 end,
            view = function(state, app, props)
                if props and props.pane then return ui.column { class = 'other', grow = true } end
                return ui.column { grow = true,
                    ui.row { class = `hits-{state.hits}`, width = 10, height = 10 },
                    ui.row { class = 'wide', width = 600, height = 100, shrink = false, msg = 'hit' } } end }",
    )
    .unwrap();
    let app = window.app.clone();
    window.cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.workspace.reload();
            let problems = app.workspace.problems();
            assert!(problems.is_empty(), "{problems:?}");
            cx.notify();
        })
    });
    // The pane slides in first.
    for _ in 0..40 {
        window
            .cx
            .executor()
            .advance_clock(std::time::Duration::from_millis(16));
        window.settle();
    }
    window
}

/// Clicks the window's button where it shows, then where it would lie over
/// `beside`.
fn is_cut_at(window: &mut Window<'_>, beside: &'static str) {
    let (wide, next) = (window.bounds("wide"), window.bounds(beside));
    assert!(wide.right() > next.left() + px(20.), "nothing to cut");
    let y = wide.center().y;
    window.click_at(point(wide.left() + px(20.), y));
    assert!(window.shows("hits-1"));
    window.click_at(point(next.left() + px(15.), y));
    assert!(window.shows("hits-1"), "the window lies over `{beside}`");
}

#[gpui_kit::test]
fn a_window_wider_than_its_pane_is_cut_at_the_chat(cx: &mut TestAppContext) {
    let mut window = open(cx, "");
    is_cut_at(&mut window, "talk");
}

#[gpui_kit::test]
fn a_window_s_view_is_cut_at_the_one_beside_it(cx: &mut TestAppContext) {
    let mut window = open(cx, "{ key = 'pane-list', title = 'List', min = 200 }");
    is_cut_at(&mut window, "other");
}

/// The median and 95th percentile of 1,000 frames drawn whole.
fn frames(window: &mut Window<'_>) -> [std::time::Duration; 2] {
    let app = window.app.clone();
    let mut frame = || {
        window.cx.update(|window, cx| {
            app.update(cx, |_, cx| cx.notify());
            let start = std::time::Instant::now();
            window.refresh();
            window.draw(cx).clear(cx);
            start.elapsed()
        })
    };
    for _ in 0..50 {
        frame();
    }
    let mut runs: Vec<_> = (0..1000).map(|_| frame()).collect();
    runs.sort();
    [runs[500], runs[950]]
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_window_beside_the_chat(cx: &mut TestAppContext) {
    // A window of 60 lines, each wider than its pane.
    let lines = "return mod { view = function(state, app, props)
        local lines = {}
        for line = 1, 60 do
            lines[line] = ui.row { width = 600, shrink = false, ui.text(`Worktree {line}`), ui.spacer(), ui.text(`{line} GiB`) }
        end
        return ui.column { grow = true, gap = 'none', table.unpack(lines) } end }";
    for (name, panes) in [
        ("one view", ""),
        (
            "two views",
            "{ key = 'pane-list', title = 'List', min = 200 }",
        ),
    ] {
        let mut window = open(cx, panes);
        let root = window._folder.path().to_owned();
        std::fs::write(root.join("mods/wide/main.luau"), lines).unwrap();
        let cut = std::fs::read_to_string(root.join("style.luau")).unwrap();
        let uncut = cut
            .replace(
                "cubic-bezier(0.2, 0, 0, 1)\", clip = true }",
                "cubic-bezier(0.2, 0, 0, 1)\" }",
            )
            .replace(
                "[\".window-part\"] = { clip = true }",
                "[\".window-part\"] = {}",
            );
        assert_eq!(cut.matches("clip = true").count(), 2);
        assert!(!uncut.contains("clip = true"));
        // In turns, so what else the machine does falls on both.
        let mut medians = [Vec::new(), Vec::new()];
        for _ in 0..6 {
            for (style, medians) in [&uncut, &cut].into_iter().zip(&mut medians) {
                std::fs::write(root.join("style.luau"), style).unwrap();
                let app = window.app.clone();
                window.cx.update(|_, cx| {
                    app.update(cx, |app, cx| {
                        app.workspace.reload();
                        let problems = app.workspace.problems();
                        assert!(problems.is_empty(), "{problems:?}");
                        cx.notify();
                    })
                });
                window.settle();
                medians.push(frames(&mut window));
            }
        }
        for (style, runs) in ["not cut", "cut"].into_iter().zip(&mut medians) {
            runs.sort();
            println!(
                "{name}, {style}: median {:?}, p95 {:?}",
                runs[3][0], runs[3][1]
            );
        }
    }
}
