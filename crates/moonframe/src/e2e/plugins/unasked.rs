//! The switch on a plugin's page that lets agents use its tools unasked.

use super::*;

const TOOLS: &str = r#"
return mod {
	agents = { tools = { { name = "recall", about = "Looks it up." } } },
	view = function() return ui.text "hi" end,
}
"#;

#[gpui_kit::test]
fn a_plugins_page_lets_agents_use_its_tools_unasked(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let plugins = tempfile::tempdir().unwrap();
    let folders = ["brain", "plain"].map(|name| {
        let plugin = plugins.path().join(name);
        package(&plugin, name);
        plugin
    });
    let [brain, _] = &folders;
    fs::write(brain.join("mods/brain/main.luau"), TOOLS).unwrap();
    let asks = "[plugin]\npermissions = ['chats.tools']\n";
    fs::write(brain.join("moonframe.toml"), asks).unwrap();
    for listing in packages::plugins::bundled(&folders) {
        let meets = packages::plugins::Meets {
            on: &[],
            ask: &|_| true,
        };
        packages::plugins::install_with(user.path(), &[], &listing, &|_| true, &meets).unwrap();
    }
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
    let opened = Rc::new(RefCell::new(None));
    let (then, owner) = (opened.clone(), app.clone());
    cx.update(|cx| {
        let keep = move |window, _: &mut _| *then.borrow_mut() = window;
        PluginsWindow::open(Some(owner), folders, Some(list), keep, cx);
    });
    cx.run_until_parked();
    let window = opened.borrow().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let cx = &mut cx;
    let unasked = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| app.workspace.agent_tools()[0].unasked)
    };
    until(cx, "the plugins", |cx| {
        cx.debug_bounds("plugin-on-1").is_some()
    });
    // One without tools or a page of its own has nothing to set.
    assert!(cx.debug_bounds("plugin-settings-1").is_none());
    assert!(!unasked(cx));

    click(cx, "plugin-settings-0");
    until(cx, "the switch", |cx| {
        cx.debug_bounds("plugin-unasked").is_some()
    });
    click(cx, "plugin-unasked");
    until(cx, "agents to be let", |cx| unasked(cx));
    // The switch rests until the change before is done.
    until(cx, "agents to ask again", |cx| {
        if unasked(cx) {
            click(cx, "plugin-unasked");
        }
        !unasked(cx)
    });
}
