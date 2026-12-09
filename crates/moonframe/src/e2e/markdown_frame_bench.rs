//! What a frame of a page of short markdown notes costs: 40 documents, each
//! a few lines with links, code and a quote, the app drawn again each frame.
//! Every document builds its text view's style each frame. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::markdown_frame_bench -- --ignored --nocapture

use {super::*, std::time::Duration};

const NOTES: &str = r##"
local NOTE = "Synced **3 notes** from [acme:notes](acme:notes), see [the changelog](acme:notes/changes) or `notes.md`.\n\n> A quote.\n\n- [x] An item with a [link](acme:notes/1)"
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		local notes = {}
		for _ = 1, 40 do
			table.insert(notes, ui.markdown { text = NOTE })
		end
		return shell(state, ui.column { gap = "none", scroll = true, height = 600, table.unpack(notes) })
	end,
}
"##;

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_page_of_markdown_notes(cx: &mut TestAppContext) {
    let mut window = open(cx, NOTES);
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
    println!("40 markdown notes: median frame {:?}", median(frames));
}
