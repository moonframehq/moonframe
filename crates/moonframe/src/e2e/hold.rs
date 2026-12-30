//! `hold`: a long press sends its message while the button is down, and its
//! release is no click. A short one stays a click.

use {super::*, crate::render::hold::HOLD, gpui_kit::MouseButton};

const SHELL: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg) logged(state, msg) end,
	view = function(state)
		return shell(state, ui.column { gap = "large",
			ui.row { class = "back", msg = "click", hold = "hold", width = 60, height = 30, ui.text "Back" },
			ui.row { class = "other", msg = "other", width = 60, height = 30, ui.text "Other" },
		})
	end,
}
"##;

/// Presses at `down`, waits, and lets go at `up`.
fn press(window: &mut Window<'_>, down: &'static str, up: &'static str, wait: std::time::Duration) {
    let (from, to) = (window.bounds(down).center(), window.bounds(up).center());
    let none = Modifiers::none();
    window.cx.simulate_mouse_move(from, None, none);
    window.cx.simulate_mouse_down(from, MouseButton::Left, none);
    window
        .cx
        .simulate_mouse_move(to, Some(MouseButton::Left), none);
    window.cx.executor().advance_clock(wait);
    window.settle();
    window.cx.simulate_mouse_up(to, MouseButton::Left, none);
    window.settle();
}

#[gpui_kit::test]
fn a_long_press_is_no_click_and_a_short_one_is(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    press(&mut window, "back", "back", HOLD / 2);
    assert_eq!(window.log(), "|click");
    // The first wait ended with its press.
    window.cx.executor().advance_clock(HOLD * 2);
    window.settle();
    assert_eq!(window.log(), "|click");
    press(&mut window, "back", "back", HOLD * 2);
    assert_eq!(window.log(), "|click|hold");
    press(&mut window, "back", "back", HOLD / 2);
    assert_eq!(window.log(), "|click|hold|click");
}

#[gpui_kit::test]
fn a_press_dragged_off_holds_nothing(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    press(&mut window, "back", "other", HOLD * 2);
    assert_eq!(window.log(), "");
    press(&mut window, "other", "other", HOLD * 2);
    assert_eq!(window.log(), "|other");
}
