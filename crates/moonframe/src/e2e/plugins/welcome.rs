//! A plugin turned on in the Plugins window may have the app go to it.

use super::*;

const GOES: &str = r#"
return mod {
	subscribe = { "app/show" },
	init = function() return { shown = "" } end,
	update = function(state, msg)
		state.shown ..= `{msg.value.mod} {msg.value.text} `
		return state
	end,
	view = function(state) return ui.column { ui.text(state.shown), ui.region "right" } end,
}"#;
const GREETS: &str = r#"
return mod {
	region = "right",
	subscribe = { "app/turned-on" },
	update = function(state)
		return state, { { to = "app:show", msg = { text = "Hello" } } }
	end,
	view = function() return ui.text "hi" end,
}"#;

#[gpui_kit::test]
fn turned_on_a_plugin_is_shown_once(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(GOES);
    let (user, plugin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let threads = plugin.path().join("threads");
    package(&threads, "threads");
    fs::write(threads.join("mods/threads/main.luau"), GREETS).unwrap();
    packages::link(user.path(), threads.to_str().unwrap(), &|_| Ok(())).unwrap();
    let list = plugin.path().join("plugins.json");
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
        PluginsWindow::open(
            None,
            folders,
            Some(list),
            move |window, _| *then.borrow_mut() = window,
            cx,
        );
    });
    cx.run_until_parked();
    let window = opened.borrow().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let cx = &mut cx;
    let shown = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let state = app.workspace.slot(moonframe_core::SHELL).unwrap().state();
            format!("{:?}", state.unwrap().unwrap().get("shown").unwrap())
        })
    };
    until(cx, "the list", |cx| {
        cx.debug_bounds("plugin-on-0").is_some()
    });
    assert!(!shown(cx).contains("Hello"), "a launch turns nothing on");
    click(cx, "plugin-on-0");
    until(cx, "threads to stop", |cx| !runs(&app, cx, "threads"));
    assert!(!shown(cx).contains("Hello"));
    click(cx, "plugin-on-0");
    until(cx, "threads to be shown", |cx| {
        shown(cx).contains("threads Hello")
    });
    assert_eq!(shown(cx).matches("Hello").count(), 1);
}
