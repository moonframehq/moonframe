//! What `reach_end` adds to a frame of a scrolling column: 2,000 notes,
//! scrolled into the middle, the app drawn again each frame, without and
//! with it, back to back. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::reach_end_bench -- --ignored --nocapture

use {super::*, std::time::Duration};

fn feed(reach: &str) -> String {
    format!(
        r##"
return mod {{
	init = function() return {{ log = "" }} end,
	update = function(state, msg) if msg == "more" then logged(state, "more") end end,
	view = function(state)
		local rows = {{}}
		for i = 1, 2000 do
			table.insert(rows, ui.row {{ key = `note-{{i}}`, height = 30, ui.text {{ `note {{i}}` }} }})
		end
		return shell(state, ui.column {{ class = "notes", height = 600, gap = "none", scroll = true,
			{reach} table.unpack(rows) }})
	end,
}}
"##
    )
}

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

/// The median frame of `main`'s column scrolled into its middle.
fn frames(cx: &mut TestAppContext, main: &str) -> Duration {
    let mut window = open(cx, main);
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
    let runs: Vec<Duration> = (0..200).map(|_| frame()).collect();
    median(runs)
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_column_with_and_without_reach_end(cx: &mut TestAppContext) {
    let without = frames(cx, &feed(""));
    let with = frames(cx, &feed(r#"reach_end = "more","#));
    println!(
        "2000 notes, scrolled to the middle: median frame {without:?} without reach_end, {with:?} with it"
    );
}
