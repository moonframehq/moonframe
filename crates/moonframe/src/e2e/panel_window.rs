//! `app:window` with `panel = true`: a mod opens as a panel, which closes
//! once another window takes the keyboard from it.

use super::*;

const SHELL: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if msg == "capture" then
			return state, { { to = "app:window", msg = { open = "card", panel = true } } }
		end
	end,
	view = function(state)
		return shell(state, ui.row { class = "capture", msg = "capture", ui.text "Capture" })
	end,
}
"##;

const CARD: &str = r#"
return mod {
	title = "Capture",
	window = { size = { width = 360, height = 240 }, titlebar = "hidden" },
	view = function() return ui.text "Keep this" end,
}
"#;

#[gpui_kit::test]
fn a_panel_opens_and_goes_once_another_window_takes_the_keyboard(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let card = dir.path().join("mods/card");
    std::fs::create_dir_all(&card).unwrap();
    std::fs::write(card.join("main.luau"), CARD).unwrap();
    let mut window = open_in(cx, dir);
    let count = |window: &mut Window<'_>| window.cx.update(|_, cx| cx.windows().len());
    let windows = count(&mut window);
    window.click("capture");
    assert_eq!(count(&mut window), windows + 1, "the panel opened");
    let app = window.app.clone();
    let panel = app.read_with(window.cx, |app, _| app.mod_window_handle("card"));
    let panel = panel.expect("the panel's window");
    // It takes the keyboard (the test platform leaves that to the test).
    window
        .cx
        .update(|_, cx| panel.update(cx, |_, window, _| window.activate_window()))
        .unwrap();
    window.settle();
    assert_eq!(count(&mut window), windows + 1, "keyed, it stays");
    // The main window takes the keyboard back: the panel goes.
    window.cx.update(|window, _| window.activate_window());
    window.settle();
    assert_eq!(count(&mut window), windows, "the panel closed");
}
