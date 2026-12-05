//! What a frame of many clickable elements costs: 500 buttons and 500 rows
//! with `msg`, half of them `held`, the app drawn again each frame. Run in
//! release:
//!
//!   cargo test --release -p moonframe --lib e2e::click_held_bench -- --ignored --nocapture

use {super::*, std::time::Duration};

const LIST: &str = r##"
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		local children = {}
		for i = 1, 500 do
			table.insert(children, ui.row { msg = { pick = i }, held = i % 2 == 0, height = 20,
				ui.text { `file {i}` },
				ui.button { "Open", small = true, msg = { open = i }, held = i % 2 == 0 } })
		end
		return shell(state, ui.column { gap = "none", table.unpack(children) })
	end,
}
"##;

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_many_clickable_elements(cx: &mut TestAppContext) {
    let window = open(cx, LIST);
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
        "500 rows and 500 buttons with msg: median frame {:?}",
        median(frames)
    );
}
