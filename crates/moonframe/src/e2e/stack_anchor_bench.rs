//! What a frame of a scrolling column of keyed rows costs, scrolled down,
//! where it keeps the row being read in place: 2,000 rows, the app drawn
//! again each frame. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::stack_anchor_bench -- --ignored --nocapture

use {super::*, std::time::Duration};

const FEED: &str = r##"
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		local rows = {}
		for i = 1, 2000 do
			table.insert(rows, ui.row { key = `row-{i}`, height = 30, ui.text { `row {i}` } })
		end
		return shell(state, ui.column { class = "feed", height = 600, gap = "none", scroll = true,
			table.unpack(rows) })
	end,
}
"##;

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_scrolled_column_of_keyed_rows(cx: &mut TestAppContext) {
    let mut window = open(cx, FEED);
    // Release builds name no elements: the column fills the window's top.
    window.cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-30_000.))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
    window.settle();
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
        "2000 keyed rows, scrolled down: median frame {:?}",
        median(frames)
    );
}
