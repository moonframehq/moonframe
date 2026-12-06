//! `.speaker:hover .pencil`: a child shown only while the row around it is
//! under the pointer, as a rename pencil is.

use super::*;

const SHELL: &str = r##"
return mod {
	init = function() return { log = "" } end,
	styles = {
		[".pencil"] = { background = "#ff0000", opacity = 0 },
		[".speaker:hover .pencil"] = { opacity = 1 },
	},
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "speaker", ui.text "Ada", ui.row { class = "pencil", width = 16, height = 16 } },
			ui.row { class = "away", ui.text "Elsewhere" },
		})
	end,
}
"##;

/// Whether the pencil's red shows in what was painted last.
fn pencil_shows(window: &mut Window<'_>) -> bool {
    window.cx.update(|window, _| {
        window.painted_quads().iter().any(|quad| {
            quad.background.as_solid().is_some_and(|color| {
                color.a > 0.5 && color.s > 0.9 && (color.h < 0.01 || color.h > 0.99)
            })
        })
    })
}

fn hover(window: &mut Window<'_>, selector: &'static str) {
    let at = window.bounds(selector).center();
    window.cx.simulate_mouse_move(at, None, Modifiers::none());
    window.cx.run_until_parked();
    window.settle();
}

#[gpui_kit::test]
fn a_hovered_row_shows_its_pencil(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    window.settle();
    assert!(!pencil_shows(&mut window), "hidden at rest");
    hover(&mut window, "speaker");
    assert!(pencil_shows(&mut window), "shown while its row is hovered");
    hover(&mut window, "away");
    assert!(
        !pencil_shows(&mut window),
        "hidden again once the pointer leaves"
    );
}
