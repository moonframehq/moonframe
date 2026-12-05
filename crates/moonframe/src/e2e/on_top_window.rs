//! `app:window` with `on_top` and `private`: the app's own mod opens such a
//! window; a mod from outside the app's folders is refused.

use super::*;

const SHELL: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if msg == "meet" then
			return state, { { to = "app:window", msg = { open = "meeting", on_top = true, private = true } } }
		end
	end,
	view = function(state)
		return shell(state, ui.row { class = "meet", msg = "meet", ui.text "Meet" })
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
