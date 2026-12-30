//! Simple's panel tabs and status line (`apps/simple/components`), dragged
//! with the pointer as a user does.

use super::*;

const SHELL: &str = r#"
local side_panel = use "side-panel"
local status_line = use "status-line"
return mod {
	init = function() return { log = "" } end,
	view = function(state, app)
		return shell(state, ui.column {
			ui.row { height = 200, side_panel { id = "side", width = 320, plugins = { "notes", "tasks" } } },
			ui.row { class = "wide", width = 500, ui.column { grow = true,
				status_line { id = "status", height = 28, left = { "one", "two" }, right = { "three" } } } },
			ui.row { class = "narrow", width = 100, ui.column { grow = true,
				status_line { id = "narrow", height = 28, left = { "four", "five" }, right = {} } } },
			ui.row { class = "narrow-right", width = 120, ui.column { grow = true,
				status_line { id = "narrow-right", height = 28, left = {}, right = { "six", "seven" } } } },
		})
	end,
}"#;

fn open_simple(cx: &mut TestAppContext) -> Window<'_> {
    open_simple_with(cx, SHELL)
}

/// `shell`, with Simple's components and a few mods to draw.
pub(super) fn open_simple_with<'a>(cx: &'a mut TestAppContext, shell: &str) -> Window<'a> {
    open_simple_in(cx, shell, |_| ())
}

/// The same, with what `add` puts in the app's folder first.
pub(super) fn open_simple_in<'a>(
    cx: &'a mut TestAppContext,
    shell: &str,
    add: impl FnOnce(&Path),
) -> Window<'a> {
    let dir = folder(shell);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let components = dir.path().join("components");
    std::fs::remove_file(&components).unwrap();
    std::fs::create_dir(&components).unwrap();
    for from in ["app/components", "apps/simple/components"] {
        for entry in std::fs::read_dir(root.join(from)).unwrap().flatten() {
            if entry.path().is_file() {
                std::fs::copy(entry.path(), components.join(entry.file_name())).unwrap();
            }
        }
    }
    for name in [
        "one", "two", "three", "four", "five", "six", "seven", "notes", "tasks",
    ] {
        let mods = dir.path().join("mods").join(name);
        std::fs::create_dir_all(&mods).unwrap();
        let source = format!(
            "return mod {{ init = function() return {{ hits = 0 }} end,
                update = function(state) state.hits += 1 end,
                view = function(state) return ui.row {{ class = 'w-{name}', width = 60, msg = 'hit',
                    ui.row {{ class = 'w-{name}-' .. state.hits, ui.text '{name}' }} }} end }}"
        );
        std::fs::write(mods.join("main.luau"), source).unwrap();
    }
    add(dir.path());
    open_in(cx, dir)
}

/// The instance's view, as a string to search.
pub(super) fn drawn(window: &mut Window<'_>, key: &str) -> String {
    let app = window.app.clone();
    window.cx.read_entity(&app, |app, _| {
        format!("{:?}", app.workspace.slot(key).and_then(|slot| slot.view()))
    })
}

#[gpui_kit::test]
fn a_widget_dragged_along_the_line_lands_where_it_is_dropped(cx: &mut TestAppContext) {
    let mut window = open_simple(cx);
    let left = |window: &mut Window<'_>, name| window.bounds(name).left();
    assert!(left(&mut window, "w-one") < left(&mut window, "w-two"));
    // At the right end, whatever is on the left.
    assert!(left(&mut window, "w-three") > px(400.));

    let one = window.bounds("w-one").center();
    let two = window.bounds("w-two");
    window.drag_with(
        one,
        point(two.right() - px(4.), two.center().y),
        Modifiers::none(),
    );
    assert!(left(&mut window, "w-two") < left(&mut window, "w-one"));
    // Its own click was not one, and still works.
    assert!(window.shows("w-one-0"));
    window.click("w-one");
    assert!(window.shows("w-one-1"));

    // Over to the other end, by way of the space between.
    let one = window.bounds("w-one").center();
    let space = point(window.bounds("w-three").left() - px(40.), one.y);
    window.drag_with(one, space, Modifiers::none());
    assert!(left(&mut window, "w-one") > px(300.));
    assert!(left(&mut window, "w-one") < left(&mut window, "w-three"));
    // Nothing is left of the line that said where.
    assert!(!window.shows("status-drop-line"));
}

#[gpui_kit::test]
fn a_widget_without_room_leaves_the_line(cx: &mut TestAppContext) {
    let mut window = open_simple(cx);
    assert!(window.shows("w-four"));
    assert!(!window.shows("w-five"));
    // At the right end, what fits stays against the edge.
    let line = window.bounds("narrow-right");
    assert!(!window.shows("w-seven"));
    assert!(window.bounds("w-six").right() >= line.right() - px(16.));
}

#[gpui_kit::test]
fn a_tab_dragged_past_the_last_goes_after_it(cx: &mut TestAppContext) {
    let mut window = open_simple(cx);
    let strip = window.bounds("tabs");
    let first = point(strip.left() + px(12.), strip.center().y);
    let order = |window: &mut Window<'_>| {
        let view = drawn(window, "shell/side-panel#side");
        (
            view.find("\"Notes\"").unwrap(),
            view.find("\"Tasks\"").unwrap(),
        )
    };
    let (notes, tasks) = order(&mut window);
    assert!(notes < tasks);
    let past = point(strip.right() + px(30.), strip.center().y);
    window.drag_with(first, past, Modifiers::none());
    let (notes, tasks) = order(&mut window);
    assert!(tasks < notes);
    assert!(!window.shows("tabs-drop-line"));
}
