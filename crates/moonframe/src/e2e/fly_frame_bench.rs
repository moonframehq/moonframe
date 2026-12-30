//! What a board of forty cards costs a frame: plain, with `fly` at rest, and
//! with every card crossing it, and what each move of the pointer costs with
//! a card under it. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::fly_frame_bench -- --ignored --nocapture

use {
    super::*,
    gpui_kit::MouseButton,
    std::time::{Duration, Instant},
};

/// Forty cards in four columns; a turn moves each to the next column.
fn board(fly: &str, transition: &str) -> String {
    format!(
        r##"
return mod {{
	init = function() return {{ turn = 0 }} end,
	update = function(state) state.turn += 1 end,
	styles = {{ [".card"] = {{ background = "card", radius = 12, border = "all", padding = 12, gap = 6, transition = "{transition}" }} }},
	view = function(state)
		local lanes = {{ gap = "large", align = "start" }}
		for at = 0, 3 do
			local cards = {{ grow = true, width = 0 }}
			for n = 1, 40 do
				if (n + state.turn) % 4 == at then
					table.insert(cards, ui.column {{ class = "card", {fly} carry = n,
						ui.row {{ align = "center", ui.text {{ `Card {{n}}`, weight = "semibold" }}, ui.spacer(),
							ui.row {{ width = 22, height = 22, style = {{ background = "#38bdf8", radius = 999 }} }} }},
						ui.text {{ "Running the tests", size = "small", tone = "muted" }} }})
				end
			end
			lanes[at + 1] = ui.column(cards)
		end
		return ui.row(lanes)
	end,
}}
"##
    )
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_board_that_flies(cx: &mut TestAppContext) {
    const FRAMES: usize = 400;
    let flies = "fly = `card-{n}`,";
    for (name, fly, transition, moves, carries) in [
        ("plain", "", "none", false, false),
        ("plain, a box carried", "", "none", false, true),
        ("fly, at rest", flies, "10s linear", false, false),
        ("fly, all crossing", flies, "10s linear", true, false),
        ("fly, a card carried", flies, "10s linear", false, true),
    ] {
        let mut window = open(cx, &board(fly, transition));
        window.settle();
        window.app.read_with(window.cx, |app, _| {
            let problems = app.workspace.problems();
            assert!(problems.is_empty(), "{problems:?}");
        });
        if moves {
            window
                .app
                .update(window.cx, |app, cx| app.deliver("shell", "turn".into(), cx));
        }
        // The top card of the first column: a release build knows none by name.
        let from = point(px(60.), px(60.));
        let none = Modifiers::none();
        if carries {
            window.cx.simulate_mouse_down(from, MouseButton::Left, none);
        }
        let mut frames: Vec<Duration> = (0..FRAMES)
            .map(|frame| {
                if carries {
                    let to = from + point(px(20. + frame as f32), px(frame as f32 / 2.));
                    window
                        .cx
                        .simulate_mouse_move(to, Some(MouseButton::Left), none);
                }
                window.cx.update(|window, cx| {
                    assert_eq!(cx.has_active_drag(), carries);
                    let start = Instant::now();
                    window.refresh();
                    window.draw(cx).clear(cx);
                    start.elapsed()
                })
            })
            .collect();
        if carries {
            window.cx.simulate_mouse_up(from, MouseButton::Left, none);
        }
        frames.sort();
        let (p50, p99) = (frames[FRAMES / 2], frames[FRAMES * 99 / 100]);
        println!("{name}: p50 {p50:?}, p99 {p99:?}");
    }
}
