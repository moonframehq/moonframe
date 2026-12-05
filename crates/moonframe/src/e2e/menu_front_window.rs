//! The shell's menu items act on the window in front: with a mod's window
//! there, its shortcuts still run, and the message says which window.

use {super::*, gpui_kit::AnyWindowHandle};

/// The shortcuts name `cmd` rather than `secondary` (Ctrl off macOS), so
/// the keys pressed are the same everywhere.
const SHELL: &str = r##"
return mod {
	menus = {
		{ title = "Go", items = {
			{ label = "Back", msg = "back", shortcut = "cmd-b" },
			{ label = "Forward", msg = { go = "forward" }, shortcut = "cmd-shift-k" },
			{ label = "Close Tab", msg = "close-tab", shortcut = "cmd-w" },
		} },
	},
	init = function() return { log = "" } end,
	update = function(state, msg)
		if msg == "open" then
			return state, { { to = "app:window", msg = { open = "settings" } } }
		elseif type(msg) == "table" then
			logged(state, `{msg.msg or msg.go} in {msg.window}`)
		else
			logged(state, msg)
		end
	end,
	view = function(state) return shell(state, ui.text { "shell" }) end,
}
"##;

const SETTINGS: &str = r#"
return mod {
	window = { size = { width = 360, height = 240 } },
	view = function() return ui.text "General" end,
}
"#;

/// The menu's `secondary-b` and `secondary-shift-k`, as this platform
/// binds them.
const BACK: &str = if cfg!(target_os = "macos") {
    "cmd-b"
} else {
    "ctrl-b"
};
const FORWARD: &str = if cfg!(target_os = "macos") {
    "cmd-shift-k"
} else {
    "ctrl-shift-k"
};

fn settle(pane: &mut VisualTestContext) {
    for _ in 0..4 {
        pane.run_until_parked();
        pane.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.refresh();
        });
        pane.run_until_parked();
    }
}

#[gpui_kit::test]
fn menu_items_act_on_the_mod_window_in_front(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let settings = dir.path().join("mods/settings");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("main.luau"), SETTINGS).unwrap();
    let mut window = open_in(cx, dir);
    // In the main window, the message is as written.
    window.keys(BACK);
    window.keys(FORWARD);
    assert_eq!(window.log(), "|back|forward in nil");

    let main: AnyWindowHandle = window.cx.update(|window, _| window.window_handle());
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        app.deliver("shell", moonframe_core::Data::from("open"), cx);
    });
    window.settle();
    let handle = window
        .cx
        .update(|_, cx| cx.windows())
        .into_iter()
        .find(|handle| *handle != main)
        .expect("the settings window");
    let mut pane = VisualTestContext::from_window(handle, window.cx);
    settle(&mut pane);
    // Its keys, in Settings: a table gains `window`, anything else is
    // wrapped as its `msg`.
    pane.simulate_keystrokes(BACK);
    settle(&mut pane);
    pane.simulate_keystrokes(FORWARD);
    settle(&mut pane);
    assert_eq!(
        window.log(),
        "|back|forward in nil|back in settings|forward in settings"
    );
    // Picked from the bar, the same.
    pane.update(|window, cx| {
        let id = "Go\u{1f}Back".to_owned();
        window.dispatch_action(Box::new(crate::actions::MenuSend { id }), cx);
    });
    settle(&mut pane);
    assert!(
        window
            .log()
            .ends_with("|forward in settings|back in settings"),
        "{}",
        window.log()
    );
}

#[gpui_kit::test]
fn the_keys_that_close_a_mod_window_stay_its_own(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let settings = dir.path().join("mods/settings");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("main.luau"), SETTINGS).unwrap();
    let mut window = open_in(cx, dir);
    window.keys("cmd-w");
    assert_eq!(window.log(), "|close-tab");
    let main: AnyWindowHandle = window.cx.update(|window, _| window.window_handle());
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        app.deliver("shell", moonframe_core::Data::from("open"), cx);
    });
    window.settle();
    let open = |window: &mut Window<'_>| {
        window
            .cx
            .update(|_, cx| cx.windows())
            .into_iter()
            .find(|handle| *handle != main)
    };
    let handle = open(&mut window).expect("the settings window");
    let mut pane = VisualTestContext::from_window(handle, window.cx);
    settle(&mut pane);
    // Closed by it, so not drawn again.
    pane.simulate_keystrokes("cmd-w");
    window.settle();
    assert!(open(&mut window).is_none());
    assert_eq!(window.log(), "|close-tab");
}
