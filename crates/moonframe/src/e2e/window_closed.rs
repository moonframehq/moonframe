//! `app:window` with `closed`: the mod that opened another's window hears
//! it close, once, by its button or `close`; a window closed and opened
//! again in one update reports only its own close; and what the mod does
//! on hearing it opens no window.

use super::*;

const SHELL: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		local window = nil
		if msg == "settings" then
			window = { open = "settings", closed = "settings closed" }
		elseif msg == "bare" then
			window = { open = "settings" }
		elseif msg == "again" then
			window = { open = "settings", closed = { gone = "settings" } }
		elseif msg == "loop" then
			window = { open = "settings", closed = "reopen" }
		elseif msg == "shut" then
			window = { close = "settings" }
		elseif msg == "swap" then
			-- Closed, then a new one opened, in one update.
			return state, {
				{ to = "app:window", msg = { close = "settings" } },
				{ to = "app:window", msg = { open = "settings", closed = "new closed" } },
			}
		end
		if window then
			return state, { { to = "app:window", msg = window } }
		end
		logged(state, if type(msg) == "table" then `gone {msg.gone}` else msg)
		if msg == "reopen" then
			return state, { { to = "app:window", msg = { open = "settings", closed = "reopen" } } }
		end
	end,
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "settings", msg = "settings", ui.text "Settings" },
			ui.row { class = "bare", msg = "bare", ui.text "Bare" },
			ui.row { class = "again", msg = "again", ui.text "Again" },
			ui.row { class = "loop", msg = "loop", ui.text "Loop" },
			ui.row { class = "shut", msg = "shut", ui.text "Shut" },
			ui.row { class = "swap", msg = "swap", ui.text "Swap" },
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

fn open_with_settings(cx: &mut TestAppContext) -> Window<'_> {
    let dir = folder(SHELL);
    let settings = dir.path().join("mods/settings");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("main.luau"), SETTINGS).unwrap();
    open_in(cx, dir)
}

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
    let mut window = open_with_settings(cx);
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
    window.click("bare");
    assert!(opened(&mut window));
    window.click("shut");
    assert!(!opened(&mut window));
    assert_eq!(window.log(), "|settings closed");
}

#[gpui_kit::test]
fn asked_twice_the_opener_hears_what_it_asked_last(cx: &mut TestAppContext) {
    let mut window = open_with_settings(cx);
    window.click("settings");
    window.click("again");
    // `close` closes it as its button does.
    window.click("shut");
    assert_eq!(window.log(), "|gone settings");
}

#[gpui_kit::test]
fn a_window_closed_and_opened_again_reports_only_its_own_close(cx: &mut TestAppContext) {
    let mut window = open_with_settings(cx);
    window.click("settings");
    window.click("swap");
    // The first window went without a word for the new one; that one is
    // open.
    assert!(opened(&mut window));
    assert_eq!(window.log(), "|settings closed");
    window.click("shut");
    assert!(!opened(&mut window));
    assert_eq!(window.log(), "|settings closed|new closed");
}

#[gpui_kit::test]
fn hearing_a_window_close_opens_no_window(cx: &mut TestAppContext) {
    let mut window = open_with_settings(cx);
    window.click("loop");
    window.click("shut");
    // It heard, asked for the window again, and was refused.
    assert_eq!(window.log(), "|reopen");
    assert!(!opened(&mut window));
    let app = window.app.clone();
    let refused = app.read_with(window.cx, |app, _| {
        app.workspace.problems().into_iter().any(|(name, problem)| {
            name == "shell" && problem.to_string().contains("opens no window")
        })
    });
    assert!(refused, "the reopening is the mod's error");
    // A click still opens it.
    window.click("settings");
    assert!(opened(&mut window));
}

/// A mod may be named as the close report is flushed: its own requests
/// still open windows.
#[gpui_kit::test]
fn a_mod_named_window_closed_opens_windows(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    for (name, main) in [
        ("settings", SETTINGS),
        (
            "window-closed",
            r#"
return mod {
	update = function(state, msg)
		return state, { { to = "app:window", msg = { open = "settings" } } }
	end,
	view = function() return ui.text "" end,
}
"#,
        ),
    ] {
        let folder = dir.path().join("mods").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("main.luau"), main).unwrap();
    }
    let mut window = open_in(cx, dir);
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        app.deliver("window-closed", "open".into(), cx)
    });
    window.settle();
    assert!(opened(&mut window));
}
