//! What a frame of layers costs: 40 open popovers and a dialog over a page of
//! text, each drawn after the rest of the window. The view is built once.
//! Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::layers_frame_bench -- --ignored --nocapture

use {super::*, std::time::Duration};

const LAYERS: &str = r#"
return mod { view = function()
	local rows = {}
	for i = 1, OPEN do
		table.insert(rows, ui.popover {
			open = true, side = "bottom",
			ui.text { `row {i}` },
			content = ui.column { ui.text "Rename", ui.text "Copy", ui.text "Remove" },
		})
	end
	for i = OPEN + 1, 40 do
		table.insert(rows, ui.text { `row {i}` })
	end
	table.insert(rows, ui.overlay {
		open = OPEN > 0, backdrop = true, width = 300, height = 200,
		content = ui.column { ui.text "A dialog", ui.text "over it all" },
	})
	return ui.column { grow = true, table.unpack(rows) }
end }
"#;

/// The median and the 95th percentile of 400 frames, each drawn whole.
pub(super) fn frames(cx: &mut VisualTestContext) -> String {
    let mut frame = || {
        cx.update(|window, cx| {
            let start = std::time::Instant::now();
            window.refresh();
            window.draw(cx).clear(cx);
            start.elapsed()
        })
    };
    for _ in 0..40 {
        frame();
    }
    let mut runs: Vec<Duration> = (0..400).map(|_| frame()).collect();
    runs.sort();
    format!(
        "median frame {:?}, 95th percentile {:?}, least {:?}",
        runs[200], runs[380], runs[0]
    )
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_open_layers(cx: &mut TestAppContext) {
    for (name, open_layers) in [("none open", "0"), ("40 popovers and a dialog", "40")] {
        let window = open(cx, &LAYERS.replace("OPEN", open_layers));
        // One that does not read would draw its error, and fast.
        window.app.read_with(window.cx, |app, _| {
            let problems = app.workspace.problems();
            assert!(problems.is_empty(), "{problems:?}");
        });
        println!("{name}: {}", frames(window.cx));
    }
}
