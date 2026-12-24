//! What a frame with a list of small pictures costs to paint: 32 pictures of
//! 100 strokes each, as Simple's list of versions draws them, level strokes
//! and slanted ones. The view is built once. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::pictures_frame_bench -- --ignored --nocapture

use {super::*, std::time::Duration};

/// `SLANT` is how far each stroke falls.
const PICTURES: &str = r##"
return mod { view = function()
	local pictures = {}
	for _ = 1, 32 do
		local paths = {}
		for i = 0, 99 do
			local x, y = 4 + (i % 5) * 24, 4 + math.floor(i / 5) * 4
			table.insert(paths, { points = { x, y, x + 18, y + SLANT }, stroke = 2 })
		end
		table.insert(pictures, ui.paths { width = 128, height = 88, paths = paths })
	end
	local rows = {}
	for row = 0, 3 do
		table.insert(rows, ui.row { style = { gap = 4 }, table.unpack(pictures, row * 8 + 1, row * 8 + 8) })
	end
	return ui.column { style = { gap = 4 }, table.unpack(rows) }
end }
"##;

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_list_of_pictures(cx: &mut TestAppContext) {
    for (strokes, slant) in [("level", "0"), ("slanted", "3")] {
        let window = open(cx, &PICTURES.replace("SLANT", slant));
        // One that does not read would draw its error, and fast.
        window.app.read_with(window.cx, |app, _| {
            let problems = app.workspace.problems();
            assert!(problems.is_empty(), "{problems:?}");
        });
        let mut frame = || {
            window.cx.update(|window, cx| {
                let start = std::time::Instant::now();
                window.refresh();
                window.draw(cx).clear(cx);
                start.elapsed()
            })
        };
        for _ in 0..20 {
            frame();
        }
        let frames: Vec<Duration> = (0..200).map(|_| frame()).collect();
        println!(
            "32 pictures of 100 {strokes} strokes: median frame {:?}",
            median(frames)
        );
    }
}
