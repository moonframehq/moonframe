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

/// A button sets its own hover, so its opacity goes on a box around it:
/// its own `:hover` and a hovered ancestor's both show it.
const BUTTONS: &str = r##"
return mod {
	init = function() return { log = "" } end,
	styles = {
		[".pen"] = { background = "#ff0000", opacity = 0 },
		[".speaker:hover .pen"] = { opacity = 1 },
		[".go"] = { background = "#00ff00", opacity = 0 },
		[".go:hover"] = { opacity = 1 },
	},
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "speaker", ui.text "Ada", ui.button { "Edit", class = "pen" } },
			ui.row { class = "goes", width = 160, justify = "center", ui.button { "Go", class = "go" } },
			ui.row { class = "away", ui.text "Elsewhere" },
		})
	end,
}
"##;

/// Whether a quad of hue `hue` (0 red, 1/3 green) shows, opaque enough.
fn painted(window: &mut Window<'_>, hue: f32) -> bool {
    window.cx.update(|window, _| {
        window.painted_quads().iter().any(|quad| {
            quad.background
                .as_solid()
                .is_some_and(|color| color.a > 0.5 && color.s > 0.9 && (color.h - hue).abs() < 0.01)
        })
    })
}

#[gpui_kit::test]
fn a_button_shows_on_its_own_hover_and_its_ancestors(cx: &mut TestAppContext) {
    let mut window = open(cx, BUTTONS);
    window.settle();
    let (red, green) = (0., 1. / 3.);
    assert!(
        !painted(&mut window, red) && !painted(&mut window, green),
        "both hidden at rest"
    );
    hover(&mut window, "speaker");
    assert!(
        painted(&mut window, red),
        "the pen shows on its row's hover"
    );
    assert!(!painted(&mut window, green));
    hover(&mut window, "goes");
    assert!(
        painted(&mut window, green),
        "the button shows on its own hover"
    );
    assert!(!painted(&mut window, red));
    hover(&mut window, "away");
    assert!(!painted(&mut window, red) && !painted(&mut window, green));
}
