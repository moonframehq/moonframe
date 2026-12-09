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

const INPUTS: &str = r##"
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		return shell(state, ui.column { gap = "none",
			ui.row { class = "default-one", ui.input { id = "default-one", value = "Notes" } },
			ui.row { class = "direct-one", ui.input { id = "direct-one", value = "Notes", style = { line_height = 2 } } },
			ui.row { class = "inherited-one", style = { line_height = 2 }, ui.input { id = "inherited-one", value = "Notes" } },
			ui.row { class = "overridden-one", style = { line_height = 2 }, ui.input { id = "overridden-one", value = "Notes", style = { line_height = 1 } } },
			ui.row { class = "default-many", ui.input { id = "default-many", multiline = true, rows = 3, value = "a\nb\nc" } },
			ui.row { class = "inherited-many", style = { line_height = 2 }, ui.input { id = "inherited-many", multiline = true, rows = 3, value = "a\nb\nc" } },
		})
	end,
}
"##;

#[gpui_kit::test]
fn inputs_inherit_parent_line_height_and_can_override_it(cx: &mut TestAppContext) {
    let mut window = open(cx, INPUTS);
    // Default is 1.4 of 14 px, rounded (20 px); at 2 it is 28 px, at 1 it is 14 px.
    let default_one = height(&mut window, "default-one");
    let direct_one = height(&mut window, "direct-one");
    let inherited_one = height(&mut window, "inherited-one");
    let overridden_one = height(&mut window, "overridden-one");
    near(direct_one - default_one, 8., "direct line_height");
    near(inherited_one, direct_one, "inherited matches direct");
    near(inherited_one - overridden_one, 14., "own line_height wins");
    // Three rows grow by 3 * (28 - 20) = 24 px.
    let default_many = height(&mut window, "default-many");
    let inherited_many = height(&mut window, "inherited-many");
    near(inherited_many - default_many, 24., "multiline rows");
}
