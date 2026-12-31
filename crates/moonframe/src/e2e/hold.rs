//! `hold`: a long press sends its message while the button is down, and its
//! release is no click. A short one stays a click.

use {super::*, crate::render::hold::HOLD, gpui_kit::MouseButton};

const SHELL: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg) logged(state, if type(msg) == "table" then msg.url else msg) end,
	view = function(state)
		return shell(state, ui.column { gap = "large",
			ui.row { class = "back", msg = "click", hold = "hold", width = 60, height = 30, ui.text "Back" },
			ui.row { class = "outer", msg = "outer", hold = "outer-hold", width = 200, height = 60, align = "center",
				ui.row { class = "inner", msg = "inner", hold = "inner-hold", width = 60, height = 30, ui.text "In" },
				ui.row { class = "plain", msg = "plain", width = 40, height = 30, ui.text "Plain" },
				ui.row { class = "beside", width = 60, height = 30, ui.text "Beside" },
			},
			not string.find(state.log, "goes") and ui.row { class = "goes", msg = "gone", hold = "goes", width = 60, height = 30, ui.text "Goes" },
			not string.find(state.log, "off") and ui.row { class = "off", hold = "late", width = 60, height = 30, ui.text "Off" },
			ui.row { class = "next", hold = "next", width = 60, height = 30, ui.text "Next" },
			ui.column { class = "doc", hold = "doc-hold", width = 300,
				ui.markdown { text = "[the report](https://wrapped.example) and more", link = "open" },
			},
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

#[gpui_kit::test]
fn a_press_is_held_by_the_innermost_that_wants_it(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    press(&mut window, "inner", "inner", HOLD * 2);
    assert_eq!(window.log(), "|inner-hold");
    press(&mut window, "beside", "beside", HOLD * 2);
    assert_eq!(window.log(), "|inner-hold|outer-hold");
    press(&mut window, "inner", "inner", HOLD / 2);
    assert_eq!(window.log(), "|inner-hold|outer-hold|inner");
}

#[gpui_kit::test]
fn a_long_press_clicks_nothing_inside_what_holds_it(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    press(&mut window, "plain", "plain", HOLD * 2);
    assert_eq!(window.log(), "|outer-hold");
    press(&mut window, "plain", "plain", HOLD / 2);
    assert_eq!(window.log(), "|outer-hold|plain");
}

/// Its element goes with the long press, so it hears of no release.
#[gpui_kit::test]
fn a_long_press_on_what_is_then_gone_takes_no_later_click(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    press(&mut window, "goes", "goes", HOLD * 2);
    assert_eq!(window.log(), "|goes");
    press(&mut window, "other", "other", HOLD / 2);
    assert_eq!(window.log(), "|goes|other");
}

/// Presses `what` for long enough, and halfway the shell hears `news`, as it
/// would from a provider.
fn interrupted(window: &mut Window<'_>, what: &'static str, news: &'static str) {
    let at = window.bounds(what).center();
    let none = Modifiers::none();
    window.cx.simulate_mouse_move(at, None, none);
    window.cx.simulate_mouse_down(at, MouseButton::Left, none);
    window.cx.executor().advance_clock(HOLD / 2);
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        app.workspace.send("shell", "shell", news.into());
        cx.notify();
    });
    window.settle();
    window.cx.executor().advance_clock(HOLD);
    window.settle();
    window.cx.simulate_mouse_up(at, MouseButton::Left, none);
    window.settle();
}

/// Nor does what then takes its place under the pointer.
#[gpui_kit::test]
fn a_press_on_what_goes_before_it_is_long_sends_nothing(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    interrupted(&mut window, "off", "off");
    assert_eq!(window.log(), "|off");
}

#[gpui_kit::test]
fn a_press_goes_on_while_what_it_is_on_is_drawn_again(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    interrupted(&mut window, "back", "news");
    assert_eq!(window.log(), "|news|hold");
}

/// A document's links, pictures and copy buttons hear clicks of their own.
#[gpui_kit::test]
fn a_long_press_follows_no_link_under_it(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    let doc = window.bounds("doc");
    let at = point(doc.left() + px(8.), doc.top() + px(8.));
    let mut on_link = |wait| {
        let none = Modifiers::none();
        window.cx.simulate_mouse_move(at, None, none);
        window.cx.simulate_mouse_down(at, MouseButton::Left, none);
        window.cx.executor().advance_clock(wait);
        window.settle();
        window.cx.simulate_mouse_up(at, MouseButton::Left, none);
        window.settle();
        window.log()
    };
    assert_eq!(on_link(HOLD * 2), "|doc-hold");
    assert_eq!(on_link(HOLD / 2), "|doc-hold|https://wrapped.example");
}
