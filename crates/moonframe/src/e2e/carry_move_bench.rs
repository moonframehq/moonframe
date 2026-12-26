//! What a move of a dragged card costs over many accepting targets: one
//! card carried down a column of 40 bins, each hearing it pass over and
//! leave. Times dispatching each move, the `accept` handlers included, and
//! the frame after it. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::carry_move_bench -- --ignored --nocapture

use {
    super::*,
    gpui_kit::MouseButton,
    std::time::{Duration, Instant},
};

const BOARD: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.phase == "over" then state.log = `over {msg.bin}` end
	end,
	view = function(state)
		local bins = {}
		for i = 1, 40 do
			table.insert(bins, ui.column { accept = { bin = i }, height = 12, ui.text(`bin {i}`) })
		end
		return shell(state, ui.column { gap = "none",
			-- Tall, so a fixed point lands on it: release builds name no element.
			ui.row { carry = { card = "van" }, height = 160, ui.text "card" },
			table.unpack(bins),
		})
	end,
}
"##;

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn moves_of_a_card_over_many_targets(cx: &mut TestAppContext) {
    let mut window = open(cx, BOARD);
    let start = point(px(40.), px(100.));
    let none = Modifiers::none();
    let (mut dispatch, mut frames) = (Vec::new(), Vec::new());
    for _ in 0..10 {
        window
            .cx
            .simulate_mouse_down(start, MouseButton::Left, none);
        window.settle();
        // Down the 40 bins and back, two pixels at a time.
        for step in (1..=300).chain((1..=300).rev()) {
            let at = start + point(px(0.), px(step as f32 * 2.));
            let t0 = Instant::now();
            window
                .cx
                .simulate_mouse_move(at, Some(MouseButton::Left), none);
            dispatch.push(t0.elapsed());
            let t1 = Instant::now();
            window.settle();
            frames.push(t1.elapsed());
        }
        window.cx.simulate_mouse_up(start, MouseButton::Left, none);
        window.settle();
    }
    assert!(window.log().contains("over "), "no bin heard the card");
    let n = frames.len();
    println!(
        "a card carried over 40 bins: median move {:?}, median settle after it {:?} (n={n})",
        median(dispatch),
        median(frames),
    );
}
