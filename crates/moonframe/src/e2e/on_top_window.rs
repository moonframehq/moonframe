//! `app:window` with `on_top`, `private` and `desktop`: the app's own mod
//! opens such a window; a mod from outside the app's folders is refused.

use super::*;

const SHELL: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if msg == "meet" then
			return state, { { to = "app:window", msg = { open = "meeting", on_top = true, private = true } } }
		elseif msg == "pin" then
			return state, { { to = "app:window", msg = { open = "meeting", desktop = "bottom-left" } } }
		end
	end,
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "meet", msg = "meet", ui.text "Meet" },
			ui.row { class = "pin", msg = "pin", ui.text "Pin" },
		})
	end,
}
"##;

const MEETING: &str = r#"
return mod {
	title = "Meeting",
	window = { size = { width = 320, height = 180 } },
	view = function() return ui.text "Live" end,
}
"#;

/// A mod from outside the app's folders, asking for the meeting window
/// on top when it hears `go`.
const OUTSIDER: &str = r#"
return mod {
	update = function(state, msg)
		if msg == "go" then
			return state, { { to = "app:window", msg = { open = "meeting", on_top = true } } }
		elseif msg == "pin" then
			return state, { { to = "app:window", msg = { open = "meeting", desktop = true } } }
		end
	end,
	view = function() return ui.text "outside" end,
}
"#;

#[gpui_kit::test]
fn the_apps_own_mods_alone_open_windows_on_top_or_private(cx: &mut TestAppContext) {
    let outside = tempfile::tempdir().unwrap();
    let notes = outside.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("main.luau"), OUTSIDER).unwrap();
    let dir = folder(SHELL);
    let meeting = dir.path().join("mods/meeting");
    std::fs::create_dir_all(&meeting).unwrap();
    std::fs::write(meeting.join("main.luau"), MEETING).unwrap();
    let mut window = open_in(cx, dir);
    let count = |window: &mut Window<'_>| window.cx.update(|_, cx| cx.windows().len());
    let windows = count(&mut window);
    let app = window.app.clone();
    // A mod from outside the app may not.
    let entries = app.read_with(window.cx, |app, cx| app.entries_for_tests(cx));
    entries.add_scratch("notes", &notes).unwrap();
    window.settle();
    app.update(window.cx, |app, cx| {
        app.deliver("scratch:notes", "go".into(), cx)
    });
    window.settle();
    assert_eq!(count(&mut window), windows);
    let error = app.read_with(window.cx, |app, _| {
        app.workspace
            .slot("scratch:notes")
            .and_then(|slot| slot.error())
            .map(|error| error.to_string())
            .unwrap_or_default()
    });
    assert!(
        error.contains("only the app's own mods open windows on top or private"),
        "{error}"
    );
    // The shell may.
    window.click("meet");
    assert_eq!(count(&mut window), windows + 1, "the meeting window opened");
    assert!(
        app.read_with(window.cx, |app, _| app.mod_window_handle("meeting"))
            .is_some()
    );
}

#[gpui_kit::test]
fn the_apps_own_mods_alone_open_windows_on_the_desktop(cx: &mut TestAppContext) {
    let outside = tempfile::tempdir().unwrap();
    let notes = outside.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("main.luau"), OUTSIDER).unwrap();
    let dir = folder(SHELL);
    let meeting = dir.path().join("mods/meeting");
    std::fs::create_dir_all(&meeting).unwrap();
    std::fs::write(meeting.join("main.luau"), MEETING).unwrap();
    let mut window = open_in(cx, dir);
    let count = |window: &mut Window<'_>| window.cx.update(|_, cx| cx.windows().len());
    let windows = count(&mut window);
    let app = window.app.clone();
    let entries = app.read_with(window.cx, |app, cx| app.entries_for_tests(cx));
    entries.add_scratch("notes", &notes).unwrap();
    window.settle();
    app.update(window.cx, |app, cx| {
        app.deliver("scratch:notes", "pin".into(), cx)
    });
    window.settle();
    assert_eq!(count(&mut window), windows);
    let error = app.read_with(window.cx, |app, _| {
        app.workspace
            .slot("scratch:notes")
            .and_then(|slot| slot.error())
            .map(|error| error.to_string())
            .unwrap_or_default()
    });
    assert!(
        error.contains("only the app's own mods open windows on the desktop"),
        "{error}"
    );
    window.click("pin");
    assert_eq!(count(&mut window), windows + 1, "it opened on the desktop");
    // Asked again it stays as it is.
    window.click("pin");
    assert_eq!(count(&mut window), windows + 1);
}

/// Two bubbles with room between and around them, as a list on the desktop
/// draws.
const BUBBLES: &str = r##"
return mod {
	window = { size = { width = 300, height = 300 }, titlebar = "hidden" },
	view = function()
		return ui.column {
			ui.row { width = 100, height = 40, style = { background = "#ffffff" } },
			ui.row { width = 100, height = 40 },
			ui.row { width = 100, height = 40, msg = "open" },
		}
	end,
}
"##;

#[gpui_kit::test]
fn a_window_on_the_desktop_knows_where_it_draws(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let meeting = dir.path().join("mods/meeting");
    std::fs::create_dir_all(&meeting).unwrap();
    std::fs::write(meeting.join("main.luau"), BUBBLES).unwrap();
    let mut window = open_in(cx, dir);
    window.click("meet");
    let handle = window
        .app
        .read_with(window.cx, |app, _| app.mod_window_handle("meeting"))
        .unwrap();
    let id = handle.window_id();
    let at = |x: f32, y: f32| crate::render::solid::is_at(id, point(px(x), px(y)));
    // Any other window notes nothing.
    assert!(!at(50., 20.));
    // As one does that this system puts on the desktop.
    crate::render::solid::note(id);
    window
        .cx
        .cx
        .update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    assert!(at(50., 20.), "a bubble with a background");
    assert!(at(50., 100.), "one to click");
    assert!(!at(50., 60.), "between them");
    assert!(!at(200., 20.), "beside them");
    assert!(!at(50., 200.), "under them");
    crate::render::solid::forget(id);
    assert!(!at(50., 20.));
}

/// A menu open in a `fit` row, which closes on a click beside it.
const MENU: &str = r##"
return mod {
	window = { size = { width = 300, height = 300 }, titlebar = "hidden" },
	view = function()
		return ui.column {
			ui.row {
				fit = "all",
				ui.popover { open = true, dismiss = "close", content = ui.text "Menu", ui.text "Chats" },
			},
		}
	end,
}
"##;

#[gpui_kit::test]
fn a_menu_on_the_desktop_takes_the_clicks_beside_it(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let meeting = dir.path().join("mods/meeting");
    std::fs::create_dir_all(&meeting).unwrap();
    std::fs::write(meeting.join("main.luau"), MENU).unwrap();
    let mut window = open_in(cx, dir);
    window.click("meet");
    let app = window.app.clone();
    let (handle, error) = app.read_with(window.cx, |app, _| {
        let error = app.workspace.slot("meeting").and_then(|slot| slot.error());
        let handle = app.mod_window_handle("meeting").unwrap();
        (handle, error.map(ToString::to_string))
    });
    assert_eq!(error, None);
    let id = handle.window_id();
    crate::render::solid::note(id);
    window
        .cx
        .cx
        .update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    let corner = point(px(290.), px(290.));
    assert!(crate::render::solid::is_at(id, corner));
    crate::render::solid::forget(id);
}
