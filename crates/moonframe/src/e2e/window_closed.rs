//! `app:window` with `closed`: the mod that opened another's window hears
//! it close, once, by its button or `close`.

use super::*;

const SHELL: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if msg == "settings" then
			return state, { { to = "app:window", msg = { open = "settings", closed = "settings closed" } } }
		elseif msg == "again" then
			return state, { { to = "app:window", msg = { open = "settings", closed = { gone = "settings" } } } }
		elseif msg == "shut" then
			return state, { { to = "app:window", msg = { close = "settings" } } }
		end
		logged(state, if type(msg) == "table" then `gone {msg.gone}` else msg)
	end,
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "settings", msg = "settings", ui.text "Settings" },
			ui.row { class = "again", msg = "again", ui.text "Again" },
			ui.row { class = "shut", msg = "shut", ui.text "Shut" },
		})
	end,
}
"##;

const SETTINGS: &str = r#"
return mod {
	title = "Settings",
	window = { size = { width = 360, height = 240 } },
	view = function() return ui.text "General" end,
}
"#;

fn opened(window: &mut Window<'_>) -> bool {
    let app = window.app.clone();
    let Some(handle) = app.read_with(window.cx, |app, _| app.mod_window_handle("settings")) else {
        return false;
    };
    window.cx.update(|_, cx| {
        cx.windows()
            .iter()
            .any(|open| open.window_id() == handle.window_id())
    })
}

#[gpui_kit::test]
fn the_opener_hears_its_window_close_once(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let settings = dir.path().join("mods/settings");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("main.luau"), SETTINGS).unwrap();
    let mut window = open_in(cx, dir);
    window.click("settings");
    assert!(opened(&mut window));
    assert_eq!(window.log(), "");
    // Its close button (the window goes).
    let app = window.app.clone();
    let handle = app
        .read_with(window.cx, |app, _| app.mod_window_handle("settings"))
        .unwrap();
    window
        .cx
        .update(|_, cx| handle.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    window.settle();
    assert!(!opened(&mut window));
    assert_eq!(window.log(), "|settings closed");
    // Opened again without `closed`, and closed: nothing more.
    window.click("settings");
    window.settle();
    window.click("shut");
    window.settle();
    assert!(
        window.log().ends_with("|settings closed|settings closed"),
        "{}",
        window.log()
    );
}

#[gpui_kit::test]
fn asked_twice_the_opener_hears_what_it_asked_last(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let settings = dir.path().join("mods/settings");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("main.luau"), SETTINGS).unwrap();
    let mut window = open_in(cx, dir);
    window.click("settings");
    window.click("again");
    window.settle();
    // `close` closes it as its button does.
    window.click("shut");
    window.settle();
    assert_eq!(window.log(), "|gone settings");
}
