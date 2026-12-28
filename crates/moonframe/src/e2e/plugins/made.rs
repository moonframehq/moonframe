//! A plugin that ships with the app says what it is made of before it is
//! installed; one only listed says nothing of it.

use super::*;

#[gpui_kit::test]
fn a_shipped_plugin_says_what_it_is_made_of(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    // By title: Alarm, which ships with the app, then Clock, which is listed.
    package(&dir.path().join("alarm"), "alarm");
    fs::write(dir.path().join("plugins.toml"), r#"plugins = ["./alarm"]"#).unwrap();
    let list = user.path().join("plugins.json");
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
    until(cx, "both to be offered", |cx| {
        cx.debug_bounds("plugin-install-0").is_some()
            && cx.debug_bounds("plugin-install-1").is_some()
    });
    assert!(cx.debug_bounds("plugin-made-0").is_some());
    assert!(cx.debug_bounds("plugin-size-0").is_some());
    // Both say where they are from: the app, and a repository.
    assert!(cx.debug_bounds("plugin-from-0").is_some());
    assert!(cx.debug_bounds("plugin-from-1").is_some());
    assert!(cx.debug_bounds("plugin-made-1").is_none());
    assert!(cx.debug_bounds("plugin-size-1").is_none());
}
