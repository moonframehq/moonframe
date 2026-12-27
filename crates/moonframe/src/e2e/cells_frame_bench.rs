//! What a thousand squares that change several times a second cost, from the
//! view that builds them to the painted frame: as a box each, and as one
//! `ui.cells`. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::cells_frame_bench -- --ignored --nocapture

use {
    super::*,
    std::time::{Duration, Instant},
};

const BOXES: &str = r##"
	local rows = {}
	for row = 0, 19 do
		local squares = {}
		for column = 1, 50 do
			squares[column] = SQUARES[string.sub(cells, row * 50 + column, row * 50 + column)]
		end
		rows[row + 1] = ui.row { shrink = false, style = { gap = 3 }, table.unpack(squares) }
	end
	return ui.column { style = { gap = 3 }, table.unpack(rows) }
"##;

const CELLS: &str = r##"
	return ui.cells { cells = cells, columns = 50, size = 13, gap = 3, looks = LOOKS }
"##;

/// A click on the mod's root draws other squares.
fn grid(draw: &str) -> String {
    format!(
        r##"
local LOOKS = {{ a = "#4a80e4", b = "#5c90f0", s = "#f0b03f", x = "#4c4c48", ["."] = "#1d1d1a" }}
local LETTERS = {{ "a", "b", "a", "b", "s", "x", "." }}
local SQUARES = {{}}
return mod {{
	init = function() return {{ turn = 0 }} end,
	update = function(state) state.turn += 1 end,
	view = function(state)
		for letter, color in LOOKS do
			SQUARES[letter] = ui.row {{ width = 13, height = 13, shrink = false, style = {{ background = color, radius = 3 }} }}
		end
		local letters = table.create(1000)
		for n = 1, 1000 do
			letters[n] = LETTERS[(n * 31 + state.turn * n) % 7 + 1]
		end
		local cells = table.concat(letters)
		{draw}
	end,
}}
"##
    )
}

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_thousand_squares(cx: &mut TestAppContext) {
    for (name, draw) in [("boxes", BOXES), ("ui.cells", CELLS)] {
        let window = open(cx, &grid(draw));
        window.app.read_with(window.cx, |app, _| {
            let problems = app.workspace.problems();
            assert!(problems.is_empty(), "{problems:?}");
        });
        let (mut views, mut frames) = (Vec::new(), Vec::new());
        for turn in 0..220 {
            let start = Instant::now();
            window
                .app
                .update(window.cx, |app, cx| app.deliver("shell", "turn".into(), cx));
            let view = start.elapsed();
            let frame = window.cx.update(|window, cx| {
                let start = Instant::now();
                window.refresh();
                window.draw(cx).clear(cx);
                start.elapsed()
            });
            if turn >= 20 {
                views.push(view);
                frames.push(frame);
            }
        }
        println!(
            "1,000 squares as {name}: median view {:?}, frame {:?}",
            median(views),
            median(frames)
        );
    }
}
