//! A page the app brings to Settings: a mod of the `settings` region, drawn in
//! the host's window, where its clicks reach it.

use {
    super::{settings::until, *},
    gpui_kit::MenuItem,
    moonframe_core::Data,
};

const SHELL_ASKS: &str = r#"
return mod {
	update = function(state, msg)
		return state, { { to = "app:window", msg = { open = msg } } }
	end,
	view = function()
		return ui.row {
			ui.row { class = "open", msg = "accounts", ui.text "Settings" },
			ui.row { class = "list", msg = "settings/connections", ui.text "Connections" },
		}
	end,
}
"#;

const PAGE: &str = r#"
return mod {
	region = "settings",
	tab = { title = "Accounts", icon = "key-round" },
	init = function() return { clicks = 0 } end,
	update = function(state)
		state.clicks += 1
		return state
	end,
	view = function(state)
		return ui.row { class = "page", msg = "click", ui.text(`clicks {state.clicks}`) }
	end,
}
"#;

#[gpui_kit::test]
fn an_apps_page_opens_in_settings_and_hears_its_clicks(cx: &mut TestAppContext) {
    // Settings reads its connections on a thread of its own.
    cx.executor().allow_parking();
    let dir = folder(SHELL_ASKS);
    let page = dir.path().join("mods/accounts");
    std::fs::create_dir_all(&page).unwrap();
    std::fs::write(page.join("main.luau"), PAGE).unwrap();
    let mut window = open_in(cx, dir);
    let app = window.app.clone();
    let titles: Vec<String> = app.read_with(window.cx, |app, _| {
        app.settings_pages()
            .into_iter()
            .map(|page| page.title.to_string())
            .collect()
    });
    assert_eq!(titles, ["Accounts"]);
    // The app menu offers them, with nothing connected.
    let bar = crate::actions::menus(&[]);
    assert!(bar[0].items.iter().any(|item| matches!(
        item,
        MenuItem::Action { name, .. } if name.as_ref() == "Settings…"
    )));
    window.click("open");
    window.settle();
    // Settings, not a window of the mod's own.
    assert!(app.read_with(window.cx, |app, _| {
        app.mod_window_handle("accounts").is_none()
    }));
    let windows = window.cx.update(|_, cx| cx.windows());
    assert_eq!(windows.len(), 2);
    // Its connections open by a name of their own, in the same window.
    window.click("list");
    window.settle();
    let mut settings = VisualTestContext::from_window(windows[1], window.cx);
    until(&mut settings, "the connections", |cx| {
        cx.debug_bounds("add-connection").is_some()
    });
    assert!(settings.debug_bounds("page").is_none());
    window.click("open");
    window.settle();
    assert_eq!(window.cx.update(|_, cx| cx.windows()).len(), 2);
    let mut settings = VisualTestContext::from_window(windows[1], window.cx);
    settings.run_until_parked();
    assert!(settings.debug_bounds("settings-Accounts").is_some());
    let opened = windows[1];
    let bounds = settings.debug_bounds("page").unwrap();
    settings.simulate_click(bounds.center(), Modifiers::default());
    settings.run_until_parked();
    assert_eq!(
        app.read_with(&settings, |app, _| app
            .workspace
            .slot("accounts")
            .unwrap()
            .state()
            .unwrap()
            .unwrap()),
        Data::map([("clicks", Data::Integer(1))])
    );
    // It goes with the window whose pages it shows.
    let main = app.read_with(&settings, |app, _| app.main_window_id());
    let main = windows.iter().find(|window| window.window_id() == main);
    settings.update(|_, cx| {
        main.unwrap()
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
    });
    settings.run_until_parked();
    let left = (*settings).update(|cx| cx.windows());
    assert!(!left.contains(&opened), "{left:?}");
}
