//! What a frame costs with a revision timeline's preview card open: no card,
//! three lines of a long summary, and twelve with both inline and floating cards.
//! Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::revision_timeline_bench -- --ignored --nocapture

use {super::*, crate::e2e::layers_frame_bench::frames};

fn rail(card: &str) -> String {
    r#"
local entries = {}
for i = 1, 200 do
	table.insert(entries, { id = `t{i}`, label = `{i}/200`, summary = string.rep("words of a prompt ", 27) })
end
return mod {
	init = function() return { log = "" } end,
	update = function() end,
	view = function(state)
		return shell(state, ui.revision_timeline {
			entries = entries, selected = "t20", side = "left", dates = false,
			width = 300, height = 420, CARD
		})
	end,
}
"#
    .replace("CARD", card)
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_timeline_with_its_card_open(cx: &mut TestAppContext) {
    // The selected entry's card shows without a pointer.
    for (name, card) in [
        ("no card", r#"labels = "none""#),
        ("3 lines", r#"labels = "active", preview = true"#),
        (
            "12 lines",
            r#"labels = "active", preview = true, summary_lines = 12"#,
        ),
        (
            "12 lines floating",
            r#"labels = "active", preview = true, summary_lines = 12, card_width = 320"#,
        ),
    ] {
        let mut window = open(cx, &rail(card));
        window.settle();
        // A rejected property would time an error screen instead of the ruler.
        window.app.read_with(window.cx, |app, _| {
            let problems = app.workspace.problems();
            assert!(problems.is_empty(), "{name}: {problems:?}");
        });
        println!("timeline, {name}: {}", frames(window.cx));
    }
}
