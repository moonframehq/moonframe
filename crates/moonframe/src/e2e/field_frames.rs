//! How long a window with many text fields takes to draw again, each frame
//! syncing every field with the host (`Inputs::sync`).

use {super::*, std::time::Instant};

/// A shell drawing 60 text fields.
const MANY: &str = r#"
return mod {
	init = function(previous) return previous or { log = "" } end,
	update = function(state, msg) end,
	view = function(state)
		local fields = ui.column { grow = true }
		for index = 1, 60 do
			table.insert(fields, ui.input { id = "field-" .. index, value = "" })
		end
		return shell(state, fields)
	end,
}
"#;

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_with_many_fields(cx: &mut TestAppContext) {
    let mut window = open(cx, MANY);
    let app = window.app.clone();
    let draw = |window: &mut Window<'_>| {
        app.update(window.cx, |_, cx| cx.notify());
        window.cx.update(|window, cx| {
            window.refresh();
            window.simulate_next_frame(cx);
        });
        window.cx.run_until_parked();
    };
    for _ in 0..50 {
        draw(&mut window);
    }
    const FRAMES: u32 = 1_000;
    let started = Instant::now();
    for _ in 0..FRAMES {
        draw(&mut window);
    }
    let each = started.elapsed() / FRAMES;
    eprintln!("frames_with_many_fields: {each:?} per frame (60 fields, {FRAMES} frames)");
}
