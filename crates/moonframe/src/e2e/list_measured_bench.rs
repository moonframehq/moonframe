//! What a frame of a long conversation costs: messages, half of them
//! markdown, at their end, the app drawn again each frame as it is while an
//! answer streams in; in a scrolling column, which lays out every row, and
//! in a `ui.list` of rows as tall as what they hold. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::list_measured_bench -- --ignored --nocapture

use {super::*, std::time::Duration};

const CHAT: &str = r##"
local ANSWER = "Read **three files** and changed `render.rs`:\n\n- the first [link](a:b)\n- the second\n\n```rust\nfn main() {}\n```\n\nThat is all of it, with a closing line that is long enough to wrap in the window."
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		local function row(i)
			return if i % 2 == 0
				then ui.column { key = `row-{i}`, ui.markdown { text = `{ANSWER}\n\n{i}` } }
				else ui.row { key = `row-{i}`, ui.icon { name = "check", size = "small" }, ui.text { `Ran a command, number {i}`, wrap = true } }
		end
		local rows = {}
		for i = 1, if LIST then 0 else COUNT do
			table.insert(rows, row(i))
		end
		return shell(state, if LIST
			then ui.list { gap = "normal", follow = true, height = 600, count = COUNT, row_height = { estimate = 90 }, row = row }
			else ui.column { gap = "normal", scroll = true, follow = true, height = 600, table.unpack(rows) })
	end,
}
"##;

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

fn measure(cx: &mut TestAppContext, count: usize, list: bool) {
    let mut window = open(
        cx,
        &CHAT
            .replace("COUNT", &count.to_string())
            .replace("LIST", &list.to_string()),
    );
    for _ in 0..3 {
        window.settle();
    }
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
    let frames: Vec<Duration> = (0..100).map(|_| frame()).collect();
    let kind = if list {
        "list"
    } else {
        "column"
    };
    println!(
        "{count} messages in a {kind}: median frame {:?}",
        median(frames)
    );
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_long_conversation(cx: &mut TestAppContext) {
    for count in [60, 200, 440] {
        measure(cx, count, false);
    }
    for count in [60, 200, 440, 20_000] {
        measure(cx, count, true);
    }
}
