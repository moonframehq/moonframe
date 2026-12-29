//! Simple's command palette in a window: ⌘K from the message box, the
//! keyboard's way through it, and the box taking the keyboard back.

use super::{
    simple_drag::{drawn, open_simple_with},
    *,
};

const SHELL: &str = r##"
local simple_palette = use "simple-palette"
return mod {
	menus = { { title = "View", items = { { label = "Command Palette…", msg = "palette", shortcut = "secondary-k" } } } },
	init = function() return { log = "", palette = false } end,
	update = function(state, msg)
		if msg == "palette" then
			state.palette = not state.palette
			return logged(state, if state.palette then "open" else "shut")
		elseif type(msg) == "table" and msg.palette ~= nil then
			state.palette = false
			return logged(state, if msg.palette then `picked:{msg.id}` else "closed")
		elseif type(msg) == "table" and msg.msg == "box" then
			return logged(state, `wrote:{msg.value}`)
		end
	end,
	view = function(state, app)
		local shown = table.clone(app) :: any
		shown.mods, shown.kinds = {}, {}
		shown.chat = { available = true, default = "claude", chats = {
			{ id = "one", owner = "shell", cwd = "/mods/window-1", status = "live", view = { title = "Invoice sorter", permissions = {} } },
			{ id = "two", owner = "shell", cwd = "/mods/window-2", status = "live", view = { title = "Moving checklist", permissions = {} } },
		} }
		return shell(state, ui.column {
			ui.row { class = "box", ui.input { id = "box", grow = true, value = "", change = { msg = "box" } } },
			state.palette and simple_palette { id = "palette", app = shown, apps = { kept = {}, recent = {}, all = {} } },
		})
	end,
}
"##;

const KEY: &str = if cfg!(target_os = "macos") {
    "cmd-k"
} else {
    "ctrl-k"
};

/// Only the window in front hears where the keyboard goes.
fn activate(window: &mut Window<'_>) {
    window.cx.update(|window, _| window.activate_window());
    window.settle();
}

/// Opens it with its key, from the message box.
fn opened(window: &mut Window<'_>) {
    activate(window);
    window.click("box");
    window.keys(KEY);
    let problems = window.cx.read_entity(&window.app, |app, _| {
        format!("{:?}", app.workspace.problems())
    });
    assert_eq!(problems, "[]");
}

/// ⌘K runs on its press, though ⌘K ⌘T (Themes) begins with it, and again to
/// close what it opened.
#[gpui_kit::test]
fn the_key_opens_and_closes_it_from_the_message_box(cx: &mut TestAppContext) {
    let mut window = open_simple_with(cx, SHELL);
    opened(&mut window);
    assert_eq!(window.log(), "|open");
    window.keys(KEY);
    assert_eq!(window.log(), "|open|shut");
}

#[gpui_kit::test]
fn typing_goes_to_its_field_and_return_picks_what_is_found(cx: &mut TestAppContext) {
    let mut window = open_simple_with(cx, SHELL);
    opened(&mut window);
    window.typed("moving");
    let palette = drawn(&mut window, "shell/simple-palette#palette");
    assert!(palette.contains("Moving checklist"), "{palette}");
    assert!(!palette.contains("Invoice sorter"), "{palette}");
    window.keys("enter");
    assert_eq!(window.log(), "|open|picked:chat:two");
}

#[gpui_kit::test]
fn the_arrows_move_and_escape_closes(cx: &mut TestAppContext) {
    let mut window = open_simple_with(cx, SHELL);
    opened(&mut window);
    window.keys("down");
    window.keys("enter");
    assert_eq!(window.log(), "|open|picked:chat:two");
    window.keys(KEY);
    window.keys("escape");
    assert_eq!(window.log(), "|open|picked:chat:two|open|closed");
}

/// However it closes, what is typed next goes to the message box.
#[gpui_kit::test]
fn closing_it_gives_the_message_box_the_keyboard_back(cx: &mut TestAppContext) {
    let mut window = open_simple_with(cx, SHELL);
    for key in ["escape", "enter", KEY] {
        opened(&mut window);
        window.keys(key);
        faded(&mut window);
        window.typed("x");
        let log = window.log();
        let wrote = log.rsplit('|').next().unwrap_or_default();
        assert!(wrote.starts_with("wrote:x"), "after {key}: {log}");
    }
}

/// With no field to give it back to, the window has it: its keys still run.
#[gpui_kit::test]
fn its_key_opens_it_again_when_no_field_had_the_keyboard(cx: &mut TestAppContext) {
    let mut window = open_simple_with(cx, SHELL);
    window.keys(KEY);
    window.keys("escape");
    faded(&mut window);
    window.keys(KEY);
    assert_eq!(window.log(), "|open|closed|open");
}

/// Waits for the palette to have faded away.
fn faded(window: &mut Window<'_>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while window.shows("simple-palette-field") {
        assert!(std::time::Instant::now() < deadline, "it never went");
        std::thread::sleep(std::time::Duration::from_millis(16));
        window.settle();
    }
}

/// A field that is clicked, not one that takes the keyboard as it appears,
/// gives it back too: to the last one used, not an older one.
#[gpui_kit::test]
fn a_clicked_field_gives_the_keyboard_back_to_the_last_one(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r##"
return mod {
	init = function() return { log = "", more = true } end,
	update = function(state, msg)
		if msg.msg == "shut" then state.more = false end
		logged(state, `{msg.msg}:{msg.value}`)
	end,
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "one", ui.input { id = "one", grow = true, value = "", change = { msg = "one" } } },
			ui.row { class = "two", ui.input { id = "two", grow = true, value = "", change = { msg = "two" } } },
			state.more and ui.row { class = "gone", ui.input { id = "gone", grow = true, value = "", keys = { escape = "shut" } } },
		})
	end,
}
"##,
    );
    activate(&mut window);
    for field in ["one", "two", "gone"] {
        window.click(field);
    }
    window.keys("escape");
    window.typed("x");
    assert_eq!(window.log(), "|shut:|two:x");
}
