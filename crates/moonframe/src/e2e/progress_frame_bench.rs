//! Frame cost of the old segmented-box `progress` bar versus native
//! `ui.progress` for both determinate updates and indeterminate busy frames.
//! Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::progress_frame_bench -- --ignored --nocapture

use {
    super::*,
    std::time::{Duration, Instant},
};

const OLD_BUSY_BAR: &str = r##"
	local segments = {}
	for index = 1, 22 do
		segments[index] = ui.row {
			width = 10,
			height = 6,
			style = { background = if index % 3 == 0 then "accent" else "accent/45", radius = 999 },
		}
	end
	return ui.column {
		gap = "small",
		ui.row { ui.icon { name = "loader-circle", spin = true, tone = "accent" } },
		ui.row { width = 306, height = 6, style = { background = "muted-foreground/20", radius = 999, gap = 4 }, table.unpack(segments) },
	}
"##;

const NEW_BUSY_BAR: &str = r##"
	return ui.progress { busy = true, width = 306, height = 6, style = { background = "accent/18", color = "accent", radius = 999 } }
"##;

const OLD_DETERMINATE_BAR: &str = r##"
	return ui.row {
		width = 306,
		height = 6,
		style = { background = "muted-foreground/20", radius = 999 },
		ui.row { width = (state.turn % 101) / 100 * 306, height = 6, style = { background = "accent", radius = 999 } },
	}
"##;

const NEW_DETERMINATE_BAR: &str = r##"
	return ui.progress {
		value = (state.turn % 101) / 100,
		width = 306,
		height = 6,
		style = { background = "accent/18", color = "accent", radius = 999 },
	}
"##;

fn harness(body: &str) -> String {
    format!(
        r##"
return mod {{
	init = function() return {{ turn = 0 }} end,
	update = function(state) state.turn += 1 end,
	view = function(state)
		return ui.column {{
			gap = "small",
			ui.text {{ "Installing 1.11.204", weight = "semibold" }},
			(function() {body} end)(),
			ui.text {{ "Simple restarts when it is ready. Chats keep working.", size = "small", tone = "muted" }},
		}}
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
fn progress_bar_frame_cost(cx: &mut TestAppContext) {
    for (name, body, busy) in [
        ("old segmented busy", OLD_BUSY_BAR, true),
        ("native ui.progress busy", NEW_BUSY_BAR, true),
        ("old box determinate", OLD_DETERMINATE_BAR, false),
        ("native ui.progress determinate", NEW_DETERMINATE_BAR, false),
    ] {
        let window = open(cx, &harness(body));
        let mut frames = Vec::new();
        for turn in 0..220 {
            if !busy {
                window
                    .app
                    .update(window.cx, |app, cx| app.deliver("shell", "turn".into(), cx));
            } else {
                window
                    .cx
                    .update(|window, cx| window.simulate_next_frame(cx));
            }
            let frame = window.cx.update(|window, cx| {
                let start = Instant::now();
                window.refresh();
                window.draw(cx).clear(cx);
                start.elapsed()
            });
            if turn >= 20 {
                frames.push(frame);
            }
        }
        println!("{name}: median frame {:?}", median(frames));
    }
}
