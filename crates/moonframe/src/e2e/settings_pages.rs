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

#[gpui_kit::test]
fn settings_navigation_is_ordered_alphanumerically(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL_ASKS);
    for (folder_name, title, order) in [
        ("accounts", "General", 0),
        ("security", "Security", 1),
        ("chats", "Chats", 2),
        ("env", "Environment", 3),
    ] {
        let page = dir.path().join("mods").join(folder_name);
        std::fs::create_dir_all(&page).unwrap();
        std::fs::write(
            page.join("main.luau"),
            format!(
                r#"return mod {{
	region = "settings",
	order = {order},
	tab = {{ title = "{title}", icon = "settings" }},
	view = function() return ui.text "{title}" end,
}}"#
            ),
        )
        .unwrap();
    }
    let mut window = open_in(cx, dir);
    window.click("open");
    window.settle();
    let windows = window.cx.update(|_, cx| cx.windows());
    let mut settings = VisualTestContext::from_window(windows[1], window.cx);
    settings.run_until_parked();
    let mut expected = vec![
        "settings-Chats",
        "settings-Connections",
        "settings-Environment",
        "settings-General",
    ];
    if !cfg!(feature = "sealed") {
        expected.push("settings-Plugins");
    }
    expected.push("settings-Security");
    let tops: Vec<f32> = expected
        .iter()
        .map(|selector| f32::from(settings.debug_bounds(selector).expect(selector).top()))
        .collect();
    for pair in tops.windows(2) {
        assert!(
            pair[0] < pair[1],
            "expected alphanumeric sidebar order {expected:?}, got tops {tops:?}"
        );
    }
}

#[cfg(not(feature = "sealed"))]
#[gpui_kit::test]
fn settings_plugins_mod_draws_inside_plugins_and_not_in_navigation(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL_ASKS);
    let accounts = dir.path().join("mods/accounts");
    std::fs::create_dir_all(&accounts).unwrap();
    std::fs::write(accounts.join("main.luau"), PAGE).unwrap();
    let extra = dir.path().join("mods/settings-plugins");
    std::fs::create_dir_all(&extra).unwrap();
    std::fs::write(
        extra.join("main.luau"),
        r#"
return mod {
	region = "settings",
	tab = { title = "Plugins Extra", icon = "sparkles" },
	init = function() return { clicks = 0 } end,
	update = function(state)
		state.clicks += 1
		return state
	end,
	view = function(state)
		return ui.row { class = "extra", msg = "click", ui.text(`extra {state.clicks}`) }
	end,
}
"#,
    )
    .unwrap();
    let mut window = open_in(cx, dir);
    let app = window.app.clone();
    window.click("open");
    window.settle();
    let windows = window.cx.update(|_, cx| cx.windows());
    let mut settings = VisualTestContext::from_window(windows[1], window.cx);
    settings.run_until_parked();
    // Embedded in Plugins, never a sidebar entry of its own.
    assert!(settings.debug_bounds("settings-Plugins Extra").is_none());
    let plugins_nav = settings.debug_bounds("settings-Plugins").unwrap();
    settings.simulate_click(plugins_nav.center(), Modifiers::default());
    until(&mut settings, "the embedded plugins mod", |cx| {
        cx.debug_bounds("extra").is_some()
    });
    let bounds = settings.debug_bounds("extra").unwrap();
    settings.simulate_click(bounds.center(), Modifiers::default());
    settings.run_until_parked();
    assert_eq!(
        app.read_with(&settings, |app, _| app
            .workspace
            .slot("settings-plugins")
            .unwrap()
            .state()
            .unwrap()
            .unwrap()),
        Data::map([("clicks", Data::Integer(1))])
    );
}

/// The window's own bar is over the pages, as in an app that draws its own.
const BARRED: &str = r#"
return mod {
	window = { titlebar = "hidden" },
	update = function(state, msg)
		return state, { { to = "app:window", msg = { open = msg } } }
	end,
	view = function()
		return ui.row { class = "list", msg = "settings/connections", ui.text "Connections" }
	end,
}
"#;

const CATALOGUE: &str = r#"
local catalogue = use "connection-catalogue"
return mod {
	region = "settings",
	tab = { title = "Connections", icon = "link" },
	view = function()
		local presets: { any } = {}
		for n = 1, 20 do
			table.insert(presets, { id = `p{n}`, name = `Preset {n}`, kind = "http", target = "https://example.com", added = false })
		end
		return ui.column { class = "settings-body", grow = true, scroll = true, ui.row { class = "top", shrink = false, ui.text "Top" },
			catalogue { id = "page", accounts = { services = {} }, mcp = { available = true, presets = presets, imports = {} } } }
	end,
}
"#;

/// The wheel reaches what is below the window's end on Simple's Add page.
#[gpui_kit::test]
fn simples_catalogue_scrolls(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let mut window = simple_drag::open_simple_in(cx, BARRED, |dir| {
        let page = dir.join("mods/settings-connections");
        std::fs::create_dir_all(&page).unwrap();
        std::fs::write(page.join("main.luau"), CATALOGUE).unwrap();
    });
    window.click("list");
    window.settle();
    let windows = window.cx.update(|_, cx| cx.windows());
    let mut settings = VisualTestContext::from_window(windows[1], window.cx);
    until(&mut settings, "the connections", |cx| {
        cx.debug_bounds("add-connection").is_some()
    });
    let add = settings.debug_bounds("add-connection").unwrap();
    settings.simulate_click(add.center(), Modifiers::default());
    settings.run_until_parked();
    let first = settings.debug_bounds("top").unwrap();
    settings.simulate_event(ScrollEvent {
        position: first.center() + point(px(0.), px(200.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-200.))),
        ..Default::default()
    });
    settings.run_until_parked();
    let after = settings.debug_bounds("top").unwrap();
    assert!(after.origin.y < first.origin.y, "{first:?} → {after:?}");
}

#[gpui_kit::test]
fn show_settings_falls_back_to_embedded_page_when_no_other_page_exists(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL_ASKS);
    let add = dir.path().join("mods/settings-connections");
    std::fs::create_dir_all(&add).unwrap();
    std::fs::write(
        add.join("main.luau"),
        r#"
return mod {
	region = "settings",
	tab = { title = "Connections", icon = "link" },
	view = function() return ui.row { class = "add-only", ui.text "Add" } end,
}
"#,
    )
    .unwrap();
    let window = open_in(cx, dir);
    window.cx.dispatch_action(crate::actions::ShowSettings);
    window.cx.run_until_parked();
    let windows = window.cx.update(|_, cx| cx.windows());
    assert_eq!(windows.len(), 2);
    let mut settings = VisualTestContext::from_window(windows[1], window.cx);
    until(&mut settings, "the embedded Add page", |cx| {
        cx.debug_bounds("add-only").is_some()
    });
}

#[cfg(not(feature = "sealed"))]
#[gpui_kit::test]
fn plugins_search_drops_app_subscription_while_embedded_mod_is_hidden(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL_ASKS);
    let extra = dir.path().join("mods/settings-plugins");
    std::fs::create_dir_all(&extra).unwrap();
    std::fs::write(
        extra.join("main.luau"),
        r#"
return mod {
	region = "settings",
	tab = { title = "Plugins", icon = "sparkles" },
	view = function()
		return ui.row { class = "extra", ui.text "Skill" }
	end,
}
"#,
    )
    .unwrap();
    let list = dir.path().join("plugins.json");
    std::fs::write(&list, r#"{ "plugins": [] }"#).unwrap();
    let folders = Folders {
        builtin: dir.path().to_owned(),
        host: None,
        user: Some(dir.path().to_owned()),
        profile: None,
        bundled: None,
    };
    let window = open_in(cx, dir);
    let app = window.app.clone();
    let opened = std::rc::Rc::new(std::cell::RefCell::new(None));
    let opened_slot = opened.clone();
    let plugins_view = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot = plugins_view.clone();
    window.cx.update(|_, cx| {
        crate::opening::window(
            gpui_kit::WindowOptions::default(),
            move |window, cx| {
                let view = cx.new(|cx| {
                    crate::plugins_window::PluginsWindow::new(
                        Some(app.clone()),
                        folders.clone(),
                        Some(list.clone()),
                        window,
                        cx,
                    )
                });
                *slot.borrow_mut() = Some(view.clone());
                cx.new(|cx| Root::new(view, window, cx))
            },
            move |handle, _| {
                *opened_slot.borrow_mut() = handle.ok();
            },
            cx,
        );
    });
    window.cx.run_until_parked();
    let handle = opened.borrow().unwrap();
    let plugins = plugins_view.borrow().clone().unwrap();
    let mut plugins_cx = VisualTestContext::from_window(handle.into(), window.cx);
    until(&mut plugins_cx, "the embedded plugins mod", |cx| {
        cx.debug_bounds("extra").is_some()
    });
    assert!(plugins.read_with(&plugins_cx, |p, _| p.hears_app()));

    // Typing in search hides the embedded mod and drops the app observer.
    plugins_cx.simulate_keystrokes("x");
    until(&mut plugins_cx, "hidden while searching", |cx| {
        cx.debug_bounds("extra").is_none()
    });
    assert!(!plugins.read_with(&plugins_cx, |p, _| p.hears_app()));

    // Clearing search brings the embedded mod and observer back.
    plugins_cx.simulate_keystrokes("backspace");
    until(&mut plugins_cx, "restored when search clears", |cx| {
        cx.debug_bounds("extra").is_some()
    });
    assert!(plugins.read_with(&plugins_cx, |p, _| p.hears_app()));

    // Hiding the Plugins page drops the observer again.
    plugins.update(&mut plugins_cx, |p, cx| p.hide(cx));
    assert!(!plugins.read_with(&plugins_cx, |p, _| p.hears_app()));
}
