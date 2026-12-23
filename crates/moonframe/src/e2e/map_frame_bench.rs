//! What a frame of a `ui.map` costs with its buttons, its view built again
//! each frame: 40 pins over an 800 by 600 map, without and with the "Go to
//! My Location" button. No tile is needed, so a dead `https_proxy` keeps it
//! off the network; a download that gives up late may fail the run, once its
//! figures are out. Run in release:
//!
//!   https_proxy=http://127.0.0.1:1 cargo test --release -p moonframe --features map --lib e2e::map_frame_bench -- --ignored --nocapture

use {super::*, std::time::Duration};

const MAP: &str = r##"
return mod {
	init = function() return { log = "", tick = 0 } end,
	update = function(state, msg)
		if msg == "tick" then state.tick += 1 end
	end,
	view = function(state)
		local pins = {}
		for i = 1, 40 do
			pins[i] = { lat = 37.70 + i / 400, lon = -122.45 + i % 7 / 100, label = `{(state.tick + i) % 100}` }
		end
		return shell(state, ui.map { pins = pins, center = { 37.75, -122.42 }, zoom = 12,
			width = 800, height = 600, locate = LOCATE })
	end,
}
"##;

const FRAMES: usize = 1_000;

fn time(cx: &mut TestAppContext, label: &str, locate: &str) {
    let window = open(cx, &MAP.replace("LOCATE", locate));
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
    for _ in 0..50 {
        frame();
    }
    let mut frames: Vec<Duration> = (0..FRAMES).map(|_| frame()).collect();
    frames.sort();
    println!(
        "map of 40 pins, {label}: median frame {:?}, 95th {:?}",
        frames[FRAMES / 2],
        frames[FRAMES * 95 / 100]
    );
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_map_without_a_locate_button(cx: &mut TestAppContext) {
    time(cx, "+ and −", "nil");
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_map_with_a_locate_button(cx: &mut TestAppContext) {
    time(cx, "+, − and locate", "\"me\"");
}
