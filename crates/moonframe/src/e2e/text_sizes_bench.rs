//! What a frame of many sized texts costs: 1000 texts, half at a step and
//! half at pixels, every other one under a line height, and a document at
//! a size in pixels, the app drawn again each frame. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::text_sizes_bench -- --ignored --nocapture

use {super::*, std::time::Duration};

/// `SIZE` and `LINE` are swapped in for each run.
const PAGE: &str = r##"
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		local children = {}
		for i = 1, 500 do
			table.insert(children, ui.row { style = if i % 2 == 0 then LINE else nil,
				ui.text { `note {i}`, size = SIZE },
				ui.text { `edited {i} minutes ago`, size = "small" } })
		end
		table.insert(children, ui.markdown { "# Notes\n\nShip the export, then the import.\n\n- one\n- two", size = SIZE })
		return shell(state, ui.column { gap = "none", table.unpack(children) })
	end,
}
"##;

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

fn frames(cx: &mut TestAppContext, size: &str, line: &str) -> Duration {
    let window = open(cx, &PAGE.replace("SIZE", size).replace("LINE", line));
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
    median((0..200).map(|_| frame()).collect())
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_texts_at_steps(cx: &mut TestAppContext) {
    let median = frames(cx, r#""large""#, "nil");
    println!("1000 texts at steps: median frame {median:?}");
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_texts_in_pixels_and_line_heights(cx: &mut TestAppContext) {
    let median = frames(cx, "15", "{ line_height = 1.7 }");
    println!("1000 texts in pixels, half under a line height: median frame {median:?}");
}
