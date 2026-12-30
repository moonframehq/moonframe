//! What a frame of a mod's window costs: under the system's title bar, with
//! the host's bar over it, as a window on the desktop, and while Inspect
//! Element picks there. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::window_bar_bench -- --ignored --nocapture

use {super::*, crate::e2e::layers_frame_bench::frames};

const SHELL: &str = r#"
return mod {
	window = { titlebar = "TITLEBAR" },
	update = function(state)
		return state, { { to = "app:window", msg = { open = "card" } } }
	end,
	view = function() return ui.row { class = "open", msg = "open", ui.text "Open" } end,
}
"#;

const CARD: &str = r#"
return mod {
	title = "Card",
	window = { size = { width = 540, height = 480 } },
	view = function()
		local rows = {}
		for i = 1, 200 do
			table.insert(rows, ui.row { ui.text { `Stop {i}` }, ui.spacer(), ui.text { "Open", tone = "muted" } })
		end
		return ui.column { grow = true, scroll = true, table.unpack(rows) }
	end,
}
"#;

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_mods_window(cx: &mut TestAppContext) {
    for titlebar in ["system", "hidden"] {
        let dir = folder(&SHELL.replace("TITLEBAR", titlebar));
        let card = dir.path().join("mods/card");
        std::fs::create_dir_all(&card).unwrap();
        std::fs::write(card.join("main.luau"), CARD).unwrap();
        let mut window = open_in(cx, dir);
        let app = window.app.clone();
        // Not a click: a release build finds nothing by its selector.
        app.update(window.cx, |app, cx| app.deliver("shell", "open".into(), cx));
        window.settle();
        let handle = app.read_with(window.cx, |app, _| app.mod_window_handle("card"));
        let handle = handle.unwrap();
        let mut card = VisualTestContext::from_window(handle.into(), window.cx);
        card.run_until_parked();
        println!("main window {titlebar}: {}", frames(&mut card));
        // As on the desktop, where each box drawn is noted.
        crate::render::solid::note(handle.window_id());
        println!("main window {titlebar}, noted: {}", frames(&mut card));
        crate::render::solid::forget(handle.window_id());
        app.update(&mut *card, |app, cx| {
            app.toggle_inspect(cx);
            app.inspector.move_to(Some(handle.window_id()));
        });
        println!("main window {titlebar}, picking: {}", frames(&mut card));
    }
}
