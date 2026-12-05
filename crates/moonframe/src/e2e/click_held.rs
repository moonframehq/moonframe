//! `held = true`: a click's `msg` says which keys were held, as a list's
//! ⌘-click or ⇧-click selection needs, and the row can still be dragged.

use {super::*, gpui_kit::MouseButton};

const FILES: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.msg == "pick" then
			local keys = {}
			for _, key in { "shift", "alt", "ctrl", "cmd", "secondary" } do
				if msg[key] then table.insert(keys, key) end
			end
			logged(state, "pick " .. table.concat(keys, "+"))
		elseif type(msg) == "table" and msg.phase == "drop" then
			logged(state, "drop " .. tostring(msg.carry))
		end
	end,
	view = function(state)
		return shell(state, ui.column { gap = "large",
			ui.row { class = "entry", msg = "pick", held = true, carry = "report.pdf", width = 200, height = 30,
				ui.text "report.pdf" },
			ui.column { class = "folder", accept = "dropped", width = 200, height = 60, ui.text "Archive" },
		})
	end,
}
"##;

#[gpui_kit::test]
fn a_click_says_which_keys_were_held_and_the_row_still_drags(cx: &mut TestAppContext) {
    let mut window = open(cx, FILES);
    let entry = window.bounds("entry").center();
    let click = |window: &mut Window<'_>, modifiers: Modifiers| {
        window.cx.simulate_mouse_move(entry, None, modifiers);
        window.cx.simulate_click(entry, modifiers);
        window.settle();
    };
    click(&mut window, Modifiers::none());
    click(&mut window, Modifiers::shift());
    click(&mut window, Modifiers::command());
    let secondary = if cfg!(target_os = "macos") {
        "cmd+secondary"
    } else {
        "cmd"
    };
    assert_eq!(window.log(), format!("|pick |pick shift|pick {secondary}"));
    // The press still starts a drag of the row onto the folder.
    let folder = window.bounds("folder").center();
    let none = Modifiers::none();
    window
        .cx
        .simulate_mouse_down(entry, MouseButton::Left, none);
    window.settle();
    for step in 1..=8 {
        let at = entry + (folder - entry) * (step as f32 / 8.);
        window
            .cx
            .simulate_mouse_move(at, Some(MouseButton::Left), none);
        window.settle();
    }
    window.cx.simulate_mouse_up(folder, MouseButton::Left, none);
    window.settle();
    assert!(
        window.log().ends_with("|drop report.pdf"),
        "{}",
        window.log()
    );
}
