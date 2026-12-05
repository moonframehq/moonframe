//! A field's selected range and its placeholders: a new value selects its
//! first `[…]`, Tab and shift-Tab walk them, and `caret = { start, end }`
//! selects a range. What is typed replaces what is selected.

use super::*;

const PROMPT: &str = "Write about [topic] for [audience] in [tone].";

/// A field whose `up` sets the prompt; `extra` comes from the test.
fn field(extra: &str) -> String {
    format!(
        r#"
return mod {{
	init = function() return {{ log = "", text = "" }} end,
	update = function(state, msg)
		if msg.msg == "recall" then
			state.text = "{PROMPT}"
		elseif msg.msg == "type" then
			logged(state, msg.value)
		end
	end,
	view = function(state)
		return shell(state, ui.input {{ id = "ask", focus = true, value = state.text,
			change = "type", keys = {{ up = "recall" }}, {extra} }})
	end,
}}"#
    )
}

#[gpui_kit::test]
fn a_new_prompt_selects_its_first_placeholder_and_tab_walks_them(cx: &mut TestAppContext) {
    let mut window = open(cx, &field("placeholders = true"));
    window.keys("up");
    window.typed("X");
    assert!(
        window
            .log()
            .ends_with("|Write about X for [audience] in [tone]."),
        "{}",
        window.log()
    );
    window.keys("tab");
    window.typed("Y");
    assert!(
        window.log().ends_with("|Write about X for Y in [tone]."),
        "{}",
        window.log()
    );
    // Back: the placeholder before was filled, so shift-Tab is not the
    // field's; forward again to the last one.
    window.keys("tab");
    window.typed("Z");
    assert!(
        window.log().ends_with("|Write about X for Y in Z."),
        "{}",
        window.log()
    );
}

#[gpui_kit::test]
fn shift_tab_goes_back_a_placeholder(cx: &mut TestAppContext) {
    let mut window = open(cx, &field("placeholders = true"));
    window.keys("up");
    window.keys("tab");
    window.keys("tab");
    window.keys("shift-tab");
    window.typed("Q");
    assert!(
        window
            .log()
            .ends_with("|Write about [topic] for Q in [tone]."),
        "{}",
        window.log()
    );
}

#[gpui_kit::test]
fn a_caret_range_selects_it(cx: &mut TestAppContext) {
    // `[audience]` is bytes 24 to 34.
    let mut window = open(cx, &field("caret = { 24, 34 }"));
    window.keys("up");
    window.typed("readers");
    assert!(
        window
            .log()
            .ends_with("|Write about [topic] for readers in [tone]."),
        "{}",
        window.log()
    );
}

#[gpui_kit::test]
fn without_placeholders_a_new_value_selects_nothing(cx: &mut TestAppContext) {
    let mut window = open(cx, &field(r#"caret = "end""#));
    window.keys("up");
    window.typed("!");
    assert!(
        window.log().ends_with(&format!("|{PROMPT}!")),
        "{}",
        window.log()
    );
}
