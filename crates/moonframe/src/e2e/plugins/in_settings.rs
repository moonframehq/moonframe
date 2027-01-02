//! The Plugins page in an app's own Settings window.

use {
    super::*,
    crate::{
        actions::ShowPlugins,
        plugins_page::{self, PluginsPage},
    },
    gpui_kit::AppContext as _,
};

/// A plugin's mod that asks for its settings, as a button of its would.
const ASKS: &str = r#"
return mod {
	region = "right",
	update = function(state, msg)
		return state, { { to = "app:window", msg = { open = "threads-page" } } }
	end,
	view = function() return ui.text "hi" end,
}
"#;

/// Leaves no app's Settings for the tests after this one on the thread.
struct Forgotten;

impl Drop for Forgotten {
    fn drop(&mut self) {
        plugins_page::forget();
    }
}

#[gpui_kit::test]
fn an_app_shows_the_plugins_in_its_own_settings(cx: &mut TestAppContext) {
    let _forgotten = Forgotten;
    let asked = Rc::new(RefCell::new(Vec::new()));
    let hears = asked.clone();
    plugins_page::set(Rc::new(move |page, _| {
        hears.borrow_mut().push(page.map(str::to_owned));
    }));
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let plugins = tempfile::tempdir().unwrap();
    let threads = plugins.path().join("threads");
    package(&threads, "threads");
    package(&threads, "threads-page");
    fs::write(threads.join("mods/threads/main.luau"), ASKS).unwrap();
    fs::write(threads.join("mods/threads-page/main.luau"), SETTINGS).unwrap();
    packages::link(user.path(), threads.to_str().unwrap(), &|_| Ok(())).unwrap();
    let list = plugins.path().join("plugins.json");
    fs::write(&list, r#"{ "plugins": [] }"#).unwrap();
    let folders = Folders {
        builtin: dir.path().to_owned(),
        host: None,
        user: Some(user.path().to_owned()),
        profile: None,
        bundled: None,
    };
    launch(&folders, cx);
    cx.run_until_parked();
    let app = cx.update(|cx| main_windows(cx).pop().unwrap());

    // The menu, and a plugin that asks for its settings, go to the app.
    cx.update(|cx| cx.dispatch_action(&ShowPlugins));
    app.update(cx, |app, cx| app.deliver("threads", "settings".into(), cx));
    cx.run_until_parked();
    assert_eq!(*asked.borrow(), [None, Some("threads-page".to_owned())]);
    assert_eq!(cx.windows().len(), 1);

    let made = Rc::new(RefCell::new(None));
    let keeps = made.clone();
    let opened = Rc::new(RefCell::new(None));
    let then = opened.clone();
    cx.update(|cx| {
        crate::opening::window(
            gpui_kit::WindowOptions::default(),
            move |window, cx| {
                let page = PluginsPage::on(Some(list.clone()), window, cx).unwrap();
                *keeps.borrow_mut() = Some(page.clone());
                cx.new(|cx| gpui_kit::component::Root::new(page, window, cx))
            },
            move |window, _| *then.borrow_mut() = window.ok(),
            cx,
        );
    });
    cx.run_until_parked();
    let window = opened.borrow().unwrap();
    let page = made.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let cx = &mut cx;
    until(cx, "the plugin", |cx| {
        cx.debug_bounds("plugin-settings-0").is_some()
    });
    cx.update(|window, cx| page.update(cx, |page, cx| page.show(Some("threads-page"), window, cx)));
    until(cx, "its settings", |cx| cx.debug_bounds("page").is_some());
    cx.update(|_, cx| page.update(cx, |page, cx| page.hide(cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("page").is_none());
    cx.update(|window, cx| page.update(cx, |page, cx| page.show(None, window, cx)));
    until(cx, "the list", |cx| {
        cx.debug_bounds("plugin-settings-0").is_some()
    });
}
