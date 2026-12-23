//! A multiline field with `max_rows` is as tall as the rows its text wraps
//! to, not only its line breaks: from its first frame, as its width changes,
//! up to `max_rows`, and back down as its text goes. `grow = true` sizes
//! its body another way and grows the same.

use {
    super::*,
    moonframe_core::{Action, Data},
};

const FIELDS: &str = r#"
local LONG = string.rep("words that wrap ", 12)
local MANY = string.rep("words that wrap ", 80)
return mod {
	init = function() return { log = "", text = LONG, width = 320 } end,
	update = function(state, msg)
		if msg == "clear" then
			state.text = ""
		elseif msg == "many" then
			state.text = MANY
		elseif msg == "wide" then
			state.width = 900
		end
	end,
	view = function(state)
		return shell(state, ui.column { gap = "none",
			ui.column { class = "one", width = state.width,
				ui.input { id = "one", multiline = true, rows = 1, value = "short" } },
			ui.column { class = "plain", width = state.width,
				ui.input { id = "plain", multiline = true, rows = 1, max_rows = 10, value = state.text } },
			ui.row { class = "grown", width = state.width,
				ui.input { id = "grown", multiline = true, rows = 1, max_rows = 10, grow = true, value = state.text },
				ui.button { "Send" } },
		})
	end,
}"#;

fn height(window: &mut Window<'_>, selector: &'static str) -> f32 {
    f32::from(window.bounds(selector).size.height)
}

fn send(window: &mut Window<'_>, msg: &str) {
    let app = window.app.clone();
    let msg = Data::String(msg.to_owned());
    window.cx.update(|win, cx| {
        app.update(cx, |app, cx| {
            app.dispatch("shell", &Action::Send { to: None, msg }, win, cx);
        });
    });
    window.settle();
}

#[gpui_kit::test]
fn a_field_grows_with_its_wrapped_rows(cx: &mut TestAppContext) {
    let mut window = open(cx, FIELDS);
    let one = height(&mut window, "one");
    for field in ["plain", "grown"] {
        let wrapped = height(&mut window, field);
        assert!(
            wrapped > one * 2.0,
            "{field}: {wrapped} for wrapped text, {one} for a line"
        );
    }
    let narrow = height(&mut window, "plain");

    send(&mut window, "wide");
    let wide = height(&mut window, "plain");
    assert!(
        wide < narrow,
        "wider, it wraps to fewer rows: {wide} then {narrow}"
    );

    send(&mut window, "many");
    let capped = height(&mut window, "plain");
    assert!(capped > wide, "{capped} after {wide}");
    assert!(
        capped < one * 10.0,
        "it stops at `max_rows`: {capped}, {one} a line"
    );

    send(&mut window, "clear");
    assert_eq!(height(&mut window, "plain"), one, "it shrinks back");
    let grown = height(&mut window, "grown");
    assert!(grown < one * 2.0, "`grow` shrinks back too: {grown}");
}
