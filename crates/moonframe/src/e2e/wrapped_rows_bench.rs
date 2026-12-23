//! What a frame of multiline fields costs, each holding text that wraps:
//! 40 with `max_rows` (sized to their wrapped rows), 40 with `grow`, the app
//! drawn again each frame. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::wrapped_rows_bench -- --ignored --nocapture

use {super::*, std::time::Duration};

const FIELDS: &str = r##"
local LONG = string.rep("words that wrap ", 20)
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		local children = {}
		for i = 1, 40 do
			table.insert(children, ui.input { id = `plain-{i}`, multiline = true, rows = 1, max_rows = 10, value = LONG })
			table.insert(children, ui.row { width = 360,
				ui.input { id = `grown-{i}`, multiline = true, rows = 1, max_rows = 10, grow = true, value = LONG } })
		end
		return shell(state, ui.column { width = 360, gap = "none", table.unpack(children) })
	end,
}
"##;

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_wrapping_fields(cx: &mut TestAppContext) {
    let window = open(cx, FIELDS);
    let app = window.app.clone();
    let mut frame = || {
        window.cx.update(|window, cx| {
            app.update(cx, |_, cx| cx.notify());
            let start = std::time::Instant::now();
            window.refresh();
            window.draw(cx).clear(cx);
            start.elapsed()
        })
    };
    for _ in 0..5 {
        frame();
    }
    let frames: Vec<Duration> = (0..200).map(|_| frame()).collect();
    println!(
        "80 multiline fields of wrapped text: median frame {:?}",
        median(frames)
    );
}
