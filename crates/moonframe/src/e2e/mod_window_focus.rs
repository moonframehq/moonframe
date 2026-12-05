//! A field with `focus` in a mod's own window takes the keyboard as the
//! window opens, and keeps away from it after: the main window drawing
//! many frames while the mod window drew none does not make the field
//! look new again, so a redraw of the mod window leaves focus where the
//! user put it.

use {super::*, gpui_kit::AnyWindowHandle, moonframe_core::Data};

/// Opens `pane` on `open`, passes `bump` to it, and logs what else it hears.
const SHELL: &str = r#"
return mod {
	init = function(previous) return previous or { log = "" } end,
	update = function(state, msg)
		if msg == "open" then
			return state, { { to = "app:window", msg = { open = "pane" } } }
		elseif msg == "bump" then
			return state, { { to = "pane", msg = "bump" } }
		elseif type(msg) == "string" then
			logged(state, msg)
		end
	end,
	view = function(state) return shell(state, ui.text { "shell" }) end,
}
"#;

/// A window with a request field that asks for focus, as "Make it yours"
/// has, and a reply field under it; `bump` redraws it, as a run finishing
/// does.
const PANE: &str = r#"
return mod {
	window = { size = { width = 480, height = 320 } },
	init = function() return { turns = 0 } end,
	update = function(state, msg)
		if msg == "bump" then
			state.turns += 1
			return state
		elseif type(msg) == "table" and (msg.msg == "request" or msg.msg == "reply") then
			return state, { { to = "shell", msg = msg.msg .. ":" .. msg.value } }
		end
		return nil
	end,
	view = function(state)
		return ui.column {
			grow = true,
			ui.text { "turns:" .. state.turns },
			ui.input { id = "request", focus = true, change = "request" },
			ui.row { class = "reply", ui.input { id = "reply", grow = true, change = "reply" } },
		}
	end,
}
"#;

/// Lets the mod window draw, as `Window::settle` does the main one.
fn settle(pane: &mut VisualTestContext) {
    for _ in 0..4 {
        pane.run_until_parked();
        pane.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.refresh();
        });
        pane.run_until_parked();
    }
}

#[gpui_kit::test]
fn main_window_frames_do_not_send_a_mod_windows_focus_back(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let mods = dir.path().join("mods/pane");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::write(mods.join("main.luau"), PANE).unwrap();
    let mut window = open_in(cx, dir);
    let main: AnyWindowHandle = window.cx.update(|window, _| window.window_handle());
    let tell = |window: &mut Window<'_>, msg: &str| {
        let app = window.app.clone();
        app.update(window.cx, |app, cx| {
            app.deliver("shell", Data::from(msg), cx);
        });
        window.settle();
    };
    tell(&mut window, "open");
    let handle = window
        .cx
        .update(|_, cx| cx.windows())
        .into_iter()
        .find(|handle| *handle != main)
        .expect("the pane's window");
    let mut pane = VisualTestContext::from_window(handle, window.cx);
    settle(&mut pane);
    // Opened, the request field has the keyboard.
    pane.simulate_input("a");
    settle(&mut pane);
    assert_eq!(window.log(), "|request:a");

    // The user moves to the reply.
    let reply = pane
        .debug_bounds("reply")
        .expect("the reply field")
        .center();
    pane.simulate_mouse_move(reply, None, Modifiers::none());
    pane.simulate_click(reply, Modifiers::none());
    settle(&mut pane);
    pane.simulate_input("b");
    settle(&mut pane);
    assert_eq!(window.log(), "|request:a|reply:b");

    // The main window goes on drawing (an agent's spinner in it) while
    // nothing changes in the pane; then a run finishes and it draws again.
    for _ in 0..3 {
        window.settle();
    }
    tell(&mut window, "bump");
    settle(&mut pane);
    pane.simulate_input("c");
    settle(&mut pane);
    assert_eq!(window.log(), "|request:a|reply:b|reply:bc");
}
