//! `size` in pixels and `line_height`: text drawn at the pixels a mod asks
//! for, at a line height it inherits as a multiple, both growing with the
//! page zoom; and a document's headings scaled from its body's size.

use super::*;

const PAGE: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if msg == "zoom" then
			return state, { { to = "app:zoom", msg = { scale = 1.5 } } }
		end
	end,
	view = function(state)
		return shell(state, ui.column { gap = "none",
			ui.row { class = "zoom", msg = "zoom", ui.text "Zoom" },
			ui.row { class = "loose", style = { line_height = 2 }, ui.text { "Notes", size = 15 } },
			ui.row { class = "ruled", style = { size = 15, line_height = 2 }, ui.text "Notes" },
			ui.row { class = "stepped", style = { line_height = 2 }, ui.text { "Notes", size = "large" } },
			ui.row { class = "small-doc", ui.markdown { "# Notes", size = 10 } },
			ui.row { class = "large-doc", ui.markdown { "# Notes", size = 20 } },
			ui.row { class = "tight-body", ui.markdown { "Notes", size = 20, style = { line_height = 1 } } },
			ui.row { class = "loose-body", ui.markdown { "Notes", size = 20, style = { line_height = 2 } } },
		})
	end,
}
"##;

fn height(window: &mut Window<'_>, selector: &'static str) -> f32 {
    f32::from(window.bounds(selector).size.height)
}

fn near(found: f32, expected: f32, what: &str) {
    assert!(
        (found - expected).abs() < 0.6,
        "{what}: {found} for {expected}"
    );
}

#[gpui_kit::test]
fn text_takes_pixels_and_a_line_height_that_follow_the_zoom(cx: &mut TestAppContext) {
    let mut window = open(cx, PAGE);
    // 15 px at twice its size, from the element's key or the row's style.
    near(height(&mut window, "loose"), 30., "a size key");
    near(height(&mut window, "ruled"), 30., "an inherited size");
    // A step is the theme's 14 px times 1.2, as always.
    near(height(&mut window, "stepped"), 14. * 1.2 * 2., "a step");
    window.click("zoom");
    near(height(&mut window, "loose"), 45., "pixels at 150%");
    near(
        height(&mut window, "stepped"),
        14. * 1.2 * 2. * 1.5,
        "a step at 150%",
    );
}

#[gpui_kit::test]
fn a_documents_headings_and_lines_follow_its_body_size(cx: &mut TestAppContext) {
    let mut window = open(cx, PAGE);
    // A first-level heading is 1.8 times the body, at 1.25 lines: twice the
    // body is twice the heading, whatever the frame around it adds.
    let small = height(&mut window, "small-doc");
    let large = height(&mut window, "large-doc");
    near(large - small, (20. - 10.) * 1.8 * 1.25, "a heading");
    // The body's lines are the line height the style gives.
    let tight = height(&mut window, "tight-body");
    let loose = height(&mut window, "loose-body");
    near(loose - tight, 20., "a body line");
}
