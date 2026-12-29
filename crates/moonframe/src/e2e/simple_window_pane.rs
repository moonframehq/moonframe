//! A chat's window beside the chat in Simple (`chat-stage`): one wider than
//! its pane is cut there, and is never drawn or clicked over the chat.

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
