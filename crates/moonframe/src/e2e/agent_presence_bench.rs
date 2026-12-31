//! What an agent at work costs a frame: 500 clickable rows with a button
//! each, with no agent, with one's pointer resting, and with twenty agents
//! each on its way to a row, and with one that points at a row. Run in release:
//!
//!   cargo test --release -p moonframe --lib --features chat e2e::agent_presence_bench -- --ignored --nocapture

use {
    super::*,
    moonframe_core::{SHELL, ViewAct},
    std::time::{Duration, Instant},
};

const LIST: &str = r##"
return mod {
	agents = { view = true },
	init = function() return { log = "" } end,
	view = function(state)
		local children = {}
		for i = 1, 500 do
			table.insert(children, ui.row { msg = `pick {i}`, height = 20,
				ui.text { `file {i}` },
				ui.button { "Open", small = true, msg = `open {i}` } })
		end
		return shell(state, ui.column { gap = "none", grow = true, scroll = true, table.unpack(children) })
	end,
}
"##;

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_with_agents_at_work(cx: &mut TestAppContext) {
    let window = open(cx, LIST);
    let app = window.app.clone();
    let rows: Vec<String> = window.cx.read_entity(&app, |app, cx| {
        let tree = app.read_view(SHELL, &|_| true, cx).unwrap();
        let rows = tree.nodes.iter().filter(|node| node.name == "Open");
        rows.map(|row| row.reference.clone()).collect()
    });
    let mut median = |agents: usize, points: bool| {
        let mut frames: Vec<Duration> = (0..200)
            .map(|_| {
                window.cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        for (who, row) in rows.iter().take(agents).enumerate() {
                            let who = format!("bench-{who}");
                            let _ = app.agent_goes(&who, SHELL, row, &ViewAct::Click, cx);
                        }
                        if points && app.presence.pointed().is_empty() {
                            let at = (SHELL, rows[0].as_str());
                            let _ = app.agent_points("bench-points", at, Some("Here"), cx);
                        }
                        cx.notify();
                    });
                    let start = Instant::now();
                    window.refresh();
                    window.draw(cx).clear(cx);
                    start.elapsed()
                })
            })
            .collect();
        frames.sort();
        frames[frames.len() / 2]
    };
    println!("no agent: median frame {:?}", median(0, false));
    println!("one on its way: median frame {:?}", median(1, false));
    println!("one at rest: median frame {:?}", median(0, false));
    println!("twenty on their way: median frame {:?}", median(20, false));
    println!("one that glows: median frame {:?}", median(0, true));
}
