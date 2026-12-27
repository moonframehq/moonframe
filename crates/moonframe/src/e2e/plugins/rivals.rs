//! Turning on a second plugin that does the same job asks which stay on.

use super::*;

/// Two memory plugins, the first one on: the window's rows are by name.
#[gpui_kit::test]
fn a_second_memory_plugin_asks_which_stays_on(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let plugins = tempfile::tempdir().unwrap();
    for name in ["brain", "memories"] {
        let plugin = plugins.path().join(name);
        package(&plugin, name);
        fs::write(
            plugin.join("moonframe.toml"),
            "[plugin]\nprovides = ['memory']\n",
        )
        .unwrap();
        packages::link(user.path(), plugin.to_str().unwrap(), &|_| Ok(())).unwrap();
    }
    packages::plugins::set_enabled(user.path(), "brain", false).unwrap();
    let list = plugins.path().join("plugins.json");
    fs::write(&list, LIST).unwrap();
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
    let opened = Rc::new(RefCell::new(None));
    let then = opened.clone();
    cx.update(|cx| {
        let keep = move |window, _: &mut _| *then.borrow_mut() = window;
        PluginsWindow::open(None, folders, Some(list), keep, cx);
    });
    cx.run_until_parked();
    let window = opened.borrow().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let cx = &mut cx;
    let on = |cx: &mut VisualTestContext| (runs(&app, cx, "brain"), runs(&app, cx, "memories"));
    // The switch rests until the change before is done.
    let asks = |cx: &mut VisualTestContext| {
        until(cx, "the question", |cx| {
            click(cx, "plugin-on-0");
            cx.debug_bounds("plugins-both").is_some()
        });
    };
    until(cx, "the rows", |cx| {
        cx.debug_bounds("plugin-on-1").is_some()
    });
    assert_eq!(on(cx), (false, true));

    // Neither: it stays off, and that is no problem to show.
    asks(cx);
    click(cx, "plugins-no");
    until(cx, "the window to rest", |cx| {
        cx.debug_bounds("plugins-both").is_none()
    });
    assert_eq!(on(cx), (false, true));
    assert!(cx.debug_bounds("plugins-problem").is_none());

    asks(cx);
    click(cx, "plugins-both");
    until(cx, "both to run", |cx| on(cx) == (true, true));

    // Turning one off asks nothing.
    click(cx, "plugin-on-0");
    until(cx, "brain to stop", |cx| on(cx) == (false, true));
    asks(cx);
    click(cx, "plugins-yes");
    until(cx, "only the new one", |cx| on(cx) == (true, false));
}

/// Installing one asks before it is there: it never runs unanswered.
#[gpui_kit::test]
fn a_second_memory_plugin_is_installed_once_answered(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = tempfile::tempdir().unwrap();
    packages::git_init(root.path()).unwrap();
    let builtin = root.path().join("app");
    fs::create_dir_all(&builtin).unwrap();
    fs::write(builtin.join("main.luau"), SHELL).unwrap();
    for name in ["brain", "memories"] {
        let plugin = root.path().join("plugins").join(name);
        package(&plugin, name);
        let provides = "[plugin]\nprovides = ['memory']\n";
        fs::write(plugin.join("moonframe.toml"), provides).unwrap();
    }
    let ships = "plugins = [\"../plugins/brain\"]\n";
    fs::write(builtin.join("plugins.toml"), ships).unwrap();
    let user = tempfile::tempdir().unwrap();
    let memories = root.path().join("plugins/memories");
    packages::link(user.path(), memories.to_str().unwrap(), &|_| Ok(())).unwrap();
    let list = root.path().join("plugins.json");
    fs::write(&list, r#"{ "plugins": [] }"#).unwrap();
    let folders = Folders {
        builtin,
        host: None,
        user: Some(user.path().to_owned()),
        profile: None,
        bundled: None,
    };
    launch(&folders, cx);
    cx.run_until_parked();
    let app = cx.update(|cx| main_windows(cx).pop().unwrap());
    let opened = Rc::new(RefCell::new(None));
    let then = opened.clone();
    cx.update(|cx| {
        let keep = move |window, _: &mut _| *then.borrow_mut() = window;
        PluginsWindow::open(None, folders, Some(list), keep, cx);
    });
    cx.run_until_parked();
    let window = opened.borrow().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let cx = &mut cx;
    let on = |cx: &mut VisualTestContext| (runs(&app, cx, "brain"), runs(&app, cx, "memories"));
    let there = || {
        let installed = packages::plugins::installed(user.path()).unwrap();
        installed.iter().any(|one| one.name == "brain")
    };
    let asks = |cx: &mut VisualTestContext| {
        until(cx, "the question", |cx| {
            if cx.debug_bounds("plugin-install-0").is_some() {
                click(cx, "plugin-install-0");
            }
            cx.debug_bounds("plugins-both").is_some()
        });
    };

    asks(cx);
    assert!(!there());
    click(cx, "plugins-no");
    until(cx, "the window to rest", |cx| {
        cx.debug_bounds("plugins-both").is_none()
    });
    assert!(!there());
    assert_eq!(on(cx), (false, true));

    asks(cx);
    assert!(!there());
    click(cx, "plugins-yes");
    until(cx, "only the new one", |cx| on(cx) == (true, false));
}
