//! What agents at work cost a frame: with none, with one on its way to a
//! button, with twenty, and with one whose glow stands on a button. In two
//! views: 500 clickable rows with a button each, and a list of as many beside
//! a button, whose rows out of sight are not drawn. Run in release:
//!
//!   cargo test --release -p moonframe --lib --features chat e2e::agent_presence_bench -- --ignored --nocapture

use {
    super::*,
    crate::presence::Presence,
    moonframe_core::{SHELL, ViewAct},
    std::time::{Duration, Instant},
};

const ROWS: &str = r##"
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

const LIST: &str = r##"
return mod {
	agents = { view = true },
	init = function() return { log = "" } end,
	view = function(state)
		return shell(state, ui.column { gap = "none", grow = true,
			ui.button { "Open", msg = "open" },
			ui.list { id = "files", count = 500, row_height = 20, height = 400,
				row = function(i) return ui.row { msg = `pick {i}`, height = 20, ui.text { `file {i}` }, ui.spacer(), ui.text "Value" } end },
		})
	end,
}
"##;

#[derive(Clone, Copy)]
enum Work {
    // keep-sorted start
    Glow,
    Idle,
    /// That many on their way at once.
    Ways(usize),
    // keep-sorted end
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_with_agents_at_work(cx: &mut TestAppContext) {
    for (view, source) in [("rows", ROWS), ("list", LIST)] {
        for (about, work) in [
            ("no agent", Work::Idle),
            ("one on its way", Work::Ways(1)),
            ("twenty on their way", Work::Ways(20)),
            ("one that glows", Work::Glow),
        ] {
            let mut window = open(cx, source);
            println!(
                "{view}, {about}: median frame {:?}",
                median(&mut window, work)
            );
        }
    }
}

/// Each case starts with no agent left from another.
fn median(window: &mut Window<'_>, work: Work) -> Duration {
    let app = window.app.clone();
    let buttons: Vec<String> = window.cx.read_entity(&app, |app, cx| {
        let tree = app.read_view(SHELL, &|_| true, cx).unwrap();
        let open = tree.nodes.iter().filter(|node| node.name == "Open");
        open.map(|button| button.reference.clone()).collect()
    });
    window.cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.presence = Presence::default();
            if matches!(work, Work::Glow) {
                let at = (SHELL, buttons[0].as_str());
                app.agent_points("bench-points", at, Some("Here"), cx)
                    .unwrap();
            }
        });
    });
    // The glow is on it before anything is measured.
    window.settle();
    let glows = matches!(work, Work::Glow);
    let mut frames: Vec<Duration> = (0..200)
        .map(|_| {
            window.cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    if let Work::Ways(agents) = work {
                        for (who, to) in buttons.iter().cycle().take(agents).enumerate() {
                            let who = format!("bench-{who}");
                            app.agent_goes(&who, SHELL, to, &ViewAct::Click, cx)
                                .unwrap();
                        }
                    }
                    assert_eq!(app.presence.pointed().len(), usize::from(glows));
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
}
