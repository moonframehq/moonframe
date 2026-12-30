//! `ui.input { marks }`: spans of the text a field holds painted under it,
//! in the `text-mark` look, as a draft marks the names it mentions.

use {
    super::*,
    gpui_kit::{ScaledPixels, component::ActiveTheme as _},
};

const SHELL: &str = r##"
return mod {
	init = function() return { log = "", marks = { { 4, 7 }, { 13, 18 } } } end,
	styles = { ["text-mark"] = { background = "#ff0000" } },
	update = function(state, msg)
		if msg == "clear" then
			state.marks = {}
		end
	end,
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "draft", ui.input { id = "draft", grow = true, multiline = true, value = "Hi @Ada and @Grace", marks = state.marks } },
			ui.row { class = "clear", msg = "clear", ui.text "Clear" },
		})
	end,
}
"##;

/// The red boxes painted last, left to right.
fn marked(window: &mut Window<'_>) -> Vec<Bounds<ScaledPixels>> {
    let mut found: Vec<_> = window.cx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                quad.background.as_solid().is_some_and(|color| {
                    color.a > 0.5 && color.s > 0.9 && (color.h < 0.01 || color.h > 0.99)
                })
            })
            .map(|quad| quad.bounds)
            .collect()
    });
    found.sort_by(|a, b| a.origin.x.0.total_cmp(&b.origin.x.0));
    found
}

#[gpui_kit::test]
fn a_field_paints_its_marks_under_its_text(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    window.settle();
    let marks = marked(&mut window);
    assert_eq!(marks.len(), 2, "{marks:?}");
    // On one row, apart, the second further along, each some width.
    assert_eq!(marks[0].origin.y, marks[1].origin.y);
    assert!(
        marks[0].origin.x + marks[0].size.width < marks[1].origin.x,
        "{marks:?}"
    );
    assert!(marks.iter().all(|mark| mark.size.width.0 > 0.));
    // `@Grace` (6 characters) is wider than `@Ada` (4).
    assert!(marks[1].size.width > marks[0].size.width, "{marks:?}");
    // Inside the field.
    let field = window.bounds("draft");
    let scale = window.cx.update(|window, _| window.scale_factor());
    assert!(marks.iter().all(|mark| {
        let left = mark.origin.x.0 / scale;
        left >= f32::from(field.origin.x) && left <= f32::from(field.origin.x + field.size.width)
    }));

    // No marks, nothing painted.
    window.click("clear");
    assert!(marked(&mut window).is_empty());
}

#[gpui_kit::test]
fn remote_carets_appear_at_both_ends_and_vanish_on_departure(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
return mod {
    init = function() return { log = "", positions = { 0, 5 } } end,
    update = function(state) state.positions = nil end,
    view = function(state)
        return shell(state, ui.column {
            ui.input { id = "note", multiline = true, value = "café", remote_carets = state.positions },
            ui.row { class = "leave", msg = "leave", ui.text "Leave" },
        })
    end,
}
"#,
    );
    let carets = |window: &mut Window<'_>| {
        window.cx.update(|window, cx| {
            let color = cx.theme().warning;
            window
                .painted_quads()
                .into_iter()
                .filter(|q| q.background.as_solid() == Some(color))
                .map(|q| q.bounds)
                .collect::<Vec<_>>()
        })
    };
    window.settle();
    let positions = carets(&mut window);
    assert_eq!(positions.len(), 2, "{positions:?}");
    assert_ne!(positions[0].origin.x, positions[1].origin.x);
    assert_eq!(positions[0].origin.y, positions[1].origin.y);
    window.click("leave");
    assert!(carets(&mut window).is_empty());
}
