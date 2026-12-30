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
			ui.row { width = 100, height = 40, copy = "copied" },
		}
	end,
}
"##;

/// Whether the meeting window drew something at each of `places`, once open
/// with the view `source` and drawn as on the desktop.
fn drawn_at(cx: &mut TestAppContext, source: &str, places: &[(f32, f32)]) -> Vec<bool> {
    on_desktop(cx, source, places, |_, _| {})
}

/// The same, `then` told of the window while it is as on the desktop.
fn on_desktop(
    cx: &mut TestAppContext,
    source: &str,
    places: &[(f32, f32)],
    then: impl FnOnce(&mut Window<'_>, gpui_kit::AnyWindowHandle),
) -> Vec<bool> {
    let dir = folder(SHELL);
    let meeting = dir.path().join("mods/meeting");
    std::fs::create_dir_all(&meeting).unwrap();
    std::fs::write(meeting.join("main.luau"), source).unwrap();
    let mut window = open_in(cx, dir);
    window.click("meet");
    let app = window.app.clone();
    let (handle, error) = app.read_with(window.cx, |app, _| {
        let error = app
            .workspace
            .slot("meeting")
            .and_then(|slot| slot.error())
            .map(ToString::to_string);
        (app.mod_window_handle("meeting").unwrap(), error)
    });
    assert_eq!(error, None);
    let id = handle.window_id();
    let at = || -> Vec<bool> {
        places
            .iter()
            .map(|(x, y)| crate::render::solid::is_at(id, point(px(*x), px(*y))))
            .collect()
    };
    // Any other window notes nothing.
    assert!(!at().contains(&true));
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
    let drawn = at();
    then(&mut window, handle.into());
    crate::render::solid::forget(id);
    assert!(!at().contains(&true));
    drawn
}

#[gpui_kit::test]
fn a_window_on_the_desktop_knows_where_it_draws(cx: &mut TestAppContext) {
    let places = [
        (50., 20.),
        (50., 100.),
        (50., 60.),
        (200., 20.),
        (50., 165.),
        (50., 200.),
    ];
    assert_eq!(
        drawn_at(cx, BUBBLES, &places),
        // With a background, and to click; between and beside them; to copy;
        // and under them.
        [true, true, false, false, true, false]
    );
}

/// A window of 300 by 300 showing `content`.
fn showing(content: &str) -> String {
    format!(
        r#"
return mod {{
	window = {{ size = {{ width = 300, height = 300 }}, titlebar = "hidden" }},
	view = function() return ui.column {{ {content} }} end,
}}
"#
    )
}

const BESIDE: (f32, f32) = (290., 290.);

#[gpui_kit::test]
fn a_menu_on_the_desktop_takes_the_clicks_that_close_it(cx: &mut TestAppContext) {
    // In a `fit` row it draws its own backdrop.
    let menu = r#"ui.popover { open = true, dismiss = "close", content = ui.text "Menu", ui.text "Chats" }"#;
    let fits = format!(r#"ui.row {{ fit = "all", {menu} }}"#);
    let dialog = r#"ui.overlay { open = true, dismiss = "close", content = ui.text "Sure?" }"#;
    for content in [menu, &fits, dialog] {
        assert_eq!(
            drawn_at(cx, &showing(content), &[BESIDE]),
            [true],
            "{content}"
        );
    }
}

#[gpui_kit::test]
fn a_layer_on_the_desktop_leaves_the_clicks_beside_it(cx: &mut TestAppContext) {
    // Its padding is its own, though nothing is drawn in it.
    let toast = r#"ui.overlay { open = true, backdrop = false, place = "top-start", style = { padding = 40, margin = 0 }, content = ui.text "Saved" }"#;
    let hint = r#"ui.popover { open = true, side = "bottom", align = "start", style = { padding = 40 }, content = ui.text "Hint", ui.text "Chats" }"#;
    for content in [toast, hint] {
        assert_eq!(
            drawn_at(cx, &showing(content), &[(10., 45.), BESIDE]),
            [true, false],
            "{content}"
        );
    }
}

#[gpui_kit::test]
fn a_window_on_the_desktop_stays_there_when_asked_for_plainly(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let meeting = dir.path().join("mods/meeting");
    std::fs::create_dir_all(&meeting).unwrap();
    std::fs::write(meeting.join("main.luau"), MEETING).unwrap();
    let mut window = open_in(cx, dir);
    let app = window.app.clone();
    window.click("meet");
    let id = app
        .read_with(window.cx, |app, _| app.mod_window_handle("meeting"))
        .unwrap()
        .window_id();
    // Whether asking again, with no word of the desktop, brings it forward.
    let mut comes_forward = || {
        window.cx.update(|window, _| window.activate_window());
        window.click("meet");
        let front = window.cx.update(|_, cx| cx.active_window());
        front.is_some_and(|front| front.window_id() == id)
    };
    assert!(comes_forward(), "as any window");
    crate::render::solid::note(id);
    let came = comes_forward();
    crate::render::solid::forget(id);
    assert!(!came, "one on the desktop");
}

#[gpui_kit::test]
fn a_click_beside_a_window_on_the_desktop_is_outside_its_rows(cx: &mut TestAppContext) {
    let source = r##"
return mod {
	window = { size = { width = 300, height = 300 }, titlebar = "hidden" },
	init = function() return { clicks = 0 } end,
	update = function(state, msg)
		if msg == "outside" then return { clicks = state.clicks + 1 } end
	end,
	view = function(state)
		return ui.column {
			ui.row { width = 100, height = 40, outside = "outside",
				ui.row { width = 40, height = 40, style = { background = "#ffffff" } } },
			ui.text(`clicks {state.clicks}`),
		}
	end,
}
"##;
    on_desktop(cx, source, &[], |window, handle| {
        let mut click = |down: (f32, f32), up: (f32, f32)| {
            let at = |(x, y): (f32, f32)| point(px(x), px(y));
            let sends = crate::render::solid::outsides(handle.window_id(), at(down), at(up));
            let heard = sends.len();
            window
                .cx
                .cx
                .update_window(handle, |_, window, cx| {
                    for send in sends {
                        send(window, cx);
                    }
                })
                .unwrap();
            heard
        };
        assert_eq!(click(BESIDE, BESIDE), 1);
        // On what it draws, in its own empty part, and dragged out of it.
        assert_eq!(click((20., 20.), (20., 20.)), 0);
        assert_eq!(click((80., 20.), (80., 20.)), 0);
        assert_eq!(click((80., 20.), BESIDE), 0);
        window.settle();
        let state = window.app.read_with(window.cx, |app, _| {
            let slot = app.workspace.slot("meeting").unwrap();
            slot.state().unwrap().unwrap()
        });
        assert_eq!(state.get("clicks"), Some(&moonframe_core::Data::Integer(1)));
    });
}

#[cfg(not(feature = "displays"))]
#[gpui_kit::test]
fn a_window_on_the_desktop_of_another_screen_needs_the_displays_feature(cx: &mut TestAppContext) {
    let dir = folder(&SHELL.replace(
        r#"desktop = "bottom-left""#,
        r#"desktop = "bottom-left", display = "external""#,
    ));
    let meeting = dir.path().join("mods/meeting");
    std::fs::create_dir_all(&meeting).unwrap();
    std::fs::write(meeting.join("main.luau"), MEETING).unwrap();
    let mut window = open_in(cx, dir);
    window.click("pin");
    let error = window.app.read_with(window.cx, |app, _| {
        app.workspace
            .slot("meeting")
            .and_then(|slot| slot.error())
            .map(ToString::to_string)
    });
    assert!(
        error
            .as_ref()
            .is_some_and(|error| error.contains("`displays` feature")),
        "{error:?}"
    );
}
