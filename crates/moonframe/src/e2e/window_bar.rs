//! The bar the host draws over a mod's window, as the main window's own.

use super::*;

const CARD: &str = r#"
return mod {
	title = "Card",
	window = { size = { width = 360, height = 240 }TITLEBAR },
	view = function(_, app)
		return ui.column { class = "card", grow = true, ui.text { `log:{app.window.titlebar} {app.window.width}x{app.window.height}` } }
	end,
}
"#;

/// The bar's height in the window of a card, how high the window is, and
/// what the card reads of it, in an app whose shell has `shell` and a card
/// that has `card` as their title bar.
fn opened(cx: &mut TestAppContext, shell: &str, card: &str) -> (Option<f32>, f32, String) {
    let dir = folder(&format!(
        r#"
return mod {{
	window = {{ {shell} }},
	update = function(state, msg)
		if msg == "open" then return state, {{ {{ to = "app:window", msg = {{ open = "card" }} }} }} end
	end,
	view = function(state) return ui.row {{ class = "open", msg = "open", ui.text "Open" }} end,
}}
"#
    ));
    let mods = dir.path().join("mods/card");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::write(mods.join("main.luau"), CARD.replace("TITLEBAR", card)).unwrap();
    let mut window = open_in(cx, dir);
    window.click("open");
    let app = window.app.clone();
    let handle = app.read_with(window.cx, |app, _| app.mod_window_handle("card"));
    let mut card = VisualTestContext::from_window(handle.unwrap().into(), window.cx);
    card.run_until_parked();
    let bar = card.debug_bounds("window-bar");
    let height = card.update(|window, _| f32::from(window.viewport_size().height));
    let view = app.read_with(&card, |app, _| {
        format!("{:?}", app.workspace.slot("card").unwrap().view())
    });
    let read = view.split("log:").nth(1).unwrap();
    let read = read.split('"').next().unwrap().to_owned();
    (bar.map(|bar| f32::from(bar.size.height)), height, read)
}

#[gpui_kit::test]
fn a_mods_window_has_the_bar_of_a_shell_that_draws_its_own(cx: &mut TestAppContext) {
    let (bar, height, read) = opened(cx, r#"titlebar = "hidden""#, "");
    let mac = cfg!(target_os = "macos");
    assert_eq!(bar, mac.then_some(crate::window_bar::HEIGHT));
    // On top of the size the mod asked for, which is what it reads.
    assert_eq!(
        height,
        if mac {
            280.
        } else {
            240.
        }
    );
    assert_eq!(read, "system 360x240");
}

#[gpui_kit::test]
fn a_mods_window_under_the_systems_bar_has_none(cx: &mut TestAppContext) {
    assert_eq!(opened(cx, "", ""), (None, 240., "system 360x240".into()));
}

#[gpui_kit::test]
fn a_mod_that_says_who_draws_its_title_bar_keeps_that(cx: &mut TestAppContext) {
    // The Linux test window keeps the compositor's frame, which reads so.
    let hidden = if cfg!(target_os = "linux") {
        "system"
    } else {
        "hidden"
    };
    for (says, reads) in [("system", "system"), ("hidden", hidden)] {
        let card = format!(", titlebar = \"{says}\"");
        let (bar, height, read) = opened(cx, r#"titlebar = "hidden""#, &card);
        assert_eq!((bar, height), (None, 240.), "{says}");
        assert!(read.starts_with(reads), "{read}");
    }
}

/// Settings at a page of the app's, in an app that draws its own bar.
#[cfg(feature = "connections")]
#[gpui_kit::test]
fn settings_keeps_a_page_under_its_bar_which_a_full_screen_has_not(cx: &mut TestAppContext) {
    // Settings reads its connections on a thread of its own.
    cx.executor().allow_parking();
    let dir = folder(
        r#"
return mod {
	window = { titlebar = "hidden" },
	update = function(state)
		return state, { { to = "app:window", msg = { open = "accounts" } } }
	end,
	view = function() return ui.row { class = "open", msg = "open", ui.text "Settings" } end,
}
"#,
    );
    let page = dir.path().join("mods/accounts");
    std::fs::create_dir_all(&page).unwrap();
    std::fs::write(
        page.join("main.luau"),
        r#"
return mod {
	region = "settings",
	tab = { title = "Accounts", icon = "key-round" },
	view = function() return ui.row { class = "page", ui.text "Accounts" } end,
}
"#,
    )
    .unwrap();
    // What Connections' Add shows, under the host's own header.
    let add = dir.path().join("mods/settings-connections");
    std::fs::create_dir_all(&add).unwrap();
    std::fs::write(
        add.join("main.luau"),
        r#"
return mod {
	region = "settings",
	tab = { title = "Connections", icon = "link" },
	view = function() return ui.row { class = "add", ui.text "Add" } end,
}
"#,
    )
    .unwrap();
    let mut window = open_in(cx, dir);
    window.click("open");
    window.settle();
    let settings = window.cx.update(|_, cx| cx.windows())[1];
    let mut cx = VisualTestContext::from_window(settings, window.cx);
    let cx = &mut cx;
    let area = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.update(|window, _| f32::from(crate::render::area(window).origin.y))
    };
    if !cfg!(target_os = "macos") {
        assert!(cx.debug_bounds("window-bar-page").is_none());
        assert_eq!(area(cx), 0.);
        return;
    }
    assert!(cx.debug_bounds("window-bar-sidebar").is_some());
    // Where the page's popovers and overlays may draw.
    assert_eq!(area(cx), crate::window_bar::HEIGHT);
    let page = cx.debug_bounds("page").unwrap();
    for (press, shows) in [
        ("settings-Connections", "add-connection"),
        ("add-connection", "add"),
    ] {
        let press = cx.debug_bounds(press).unwrap();
        cx.simulate_click(press.center(), Modifiers::default());
        for _ in 0..500 {
            cx.run_until_parked();
            if cx.debug_bounds(shows).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let shows = cx.debug_bounds(shows).unwrap();
        assert!(f32::from(shows.top()) >= crate::window_bar::HEIGHT);
        assert!(shows.left() >= page.left());
    }
    // Add's own header, with the way back, is over them as well.
    assert!(area(cx) > crate::window_bar::HEIGHT);
    let accounts = cx.debug_bounds("settings-Accounts").unwrap();
    cx.simulate_click(accounts.center(), Modifiers::default());
    assert_eq!(area(cx), crate::window_bar::HEIGHT);
    cx.update(|window, _| window.toggle_fullscreen());
    assert_eq!(area(cx), 0.);
    assert!(cx.debug_bounds("window-bar-page").is_none());
    assert!(cx.debug_bounds("window-bar-sidebar").is_none());
}

#[cfg(feature = "studio")]
#[gpui_kit::test]
fn the_components_browser_opens_before_its_components_load(cx: &mut TestAppContext) {
    let dir =
        folder(r#"return mod { view = function() return ui.text { "Main", class = "main" } end }"#);
    let workspace = crate::capabilities::open_for_window(dir.path(), false, None);
    let (views, natives) = (Registry::default(), Natives::default());
    let mut window = open_with_root(cx, workspace, dir, views, natives, Root::new);
    window.settle();
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.show_component("card", cx));
    let progress = app.read_with(window.cx, |app, _| app.workspace.catalogue_progress());
    assert!(progress.is_some_and(|(loaded, of)| loaded == 0 && of > 1));
    window.settle();
    app.read_with(window.cx, |app, _| {
        assert_eq!(app.workspace.catalogue_progress(), None);
        let demo = app.workspace.demo("card");
        assert!(demo.is_some_and(|(_, slot)| slot.view().is_some()));
    });
}

#[cfg(feature = "studio")]
#[gpui_kit::test]
fn the_components_browser_keeps_its_previews_under_its_bar(cx: &mut TestAppContext) {
    let dir = folder(
        r#"
return mod {
	window = { titlebar = "hidden" },
	view = function() return ui.text "Main" end,
}
"#,
    );
    let mut window = open_in(cx, dir);
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.show_component("", cx));
    window.settle();
    let gallery = window.cx.update(|_, cx| cx.windows())[1];
    let mut cx = VisualTestContext::from_window(gallery, window.cx);
    cx.run_until_parked();
    let mac = cfg!(target_os = "macos");
    assert_eq!(cx.debug_bounds("window-bar").is_some(), mac);
    // Where the previews' popovers and overlays may draw.
    let top = cx.update(|window, _| f32::from(crate::render::area(window).origin.y));
    assert_eq!(
        top,
        if mac {
            crate::window_bar::HEIGHT
        } else {
            0.
        }
    );
}
