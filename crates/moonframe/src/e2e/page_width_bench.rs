//! What a frame of a `page { width }` costs, its view built again each
//! frame: 200 sections in a page held to 720. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::page_width_bench -- --ignored --nocapture

use {super::*, std::time::Duration};

const PAGE: &str = r##"
local page = use "page"
local section = use "section"
return mod {
	init = function() return { log = "", tick = 0 } end,
	update = function(state, msg)
		if msg == "tick" then state.tick += 1 end
	end,
	view = function(state)
		local sections = {}
		for i = 1, 200 do
			table.insert(sections, section { title = `SECTION {i}`, ui.text { `tick {state.tick}` } })
		end
		return shell(state, ui.column { grow = true,
			page { title = "Workstreams", width = 720, table.unpack(sections) } })
	end,
}
"##;

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_page_held_to_a_width(cx: &mut TestAppContext) {
    let mut window = open(cx, PAGE);
    let app = window.app.clone();
    let mut frame = || {
        window.cx.update(|window, cx| {
            let start = std::time::Instant::now();
            app.update(cx, |app, cx| app.deliver("shell", "tick".into(), cx));
            window.refresh();
            window.draw(cx).clear(cx);
            start.elapsed()
        })
    };
    for _ in 0..5 {
        frame();
    }
    let frames: Vec<Duration> = (0..100).map(|_| frame()).collect();
    println!(
        "page of 200 sections held to 720, built and drawn: median frame {:?}",
        median(frames)
    );
}
