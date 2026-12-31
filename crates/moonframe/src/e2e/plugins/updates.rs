//! A plugin the app ships a newer version of, in the Plugins window.

use super::*;

fn ship(plugin: &Path, version: &str, says: &str, more: &str) {
    let dir = plugin.join("mods/notes");
    fs::create_dir_all(&dir).unwrap();
    let main = format!(
        r#"return mod {{ region = "right", view = function() return ui.text "{says}" end }}"#
    );
    fs::write(dir.join("main.luau"), main).unwrap();
    let manifest = format!("[plugin]\nversion = '{version}'\nnews = 'Says {says}.'\n{more}");
    fs::write(plugin.join("moonframe.toml"), manifest).unwrap();
}

fn says(app: &Entity<MoonframeApp>, cx: &mut VisualTestContext, text: &str) -> bool {
    app.read_with(cx, |app, _| {
        let slot = app.workspace.slot("notes");
        slot.is_some_and(|slot| format!("{:?}", slot.view()).contains(text))
    })
}

/// The app's files can be newer than the program that runs.
#[gpui_kit::test]
fn one_for_a_later_moonframe_says_so_and_cannot_be_installed(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let notes = dir.path().join("shelf/notes");
    ship(&notes, "1.0", "hello", "permissions = ['chats.hum']");
    let shipped = "plugins = ['./shelf/notes']";
    fs::write(dir.path().join("plugins.toml"), shipped).unwrap();
    let list = dir.path().join("plugins.json");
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
    let opened = Rc::new(RefCell::new(None));
    let then = opened.clone();
    cx.update(|cx| {
        let then = move |window, _: &mut gpui_kit::App| *then.borrow_mut() = window;
        PluginsWindow::open(None, folders, Some(list), then, cx);
    });
    cx.run_until_parked();
    let window = opened.borrow().unwrap();
    let mut window = VisualTestContext::from_window(window.into(), cx);
    let cx = &mut window;
    until(cx, "why it is not offered", |cx| {
        cx.debug_bounds("plugin-too-new-0").is_some()
    });
    click(cx, "plugin-install-0");
    cx.run_until_parked();
    assert!(cx.debug_bounds("plugins-problem").is_none());
    assert!(!user.path().join("packages").exists());
}

#[gpui_kit::test]
fn a_newer_version_is_put_in_place_and_taken_back(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let notes = dir.path().join("shelf/notes");
    ship(&notes, "1.0", "hello", "");
    fs::write(
        dir.path().join("plugins.toml"),
        "plugins = ['./shelf/notes']",
    )
    .unwrap();
    let list = dir.path().join("plugins.json");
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
    let open = |cx: &mut TestAppContext| {
        let then = opened.clone();
        let (folders, list) = (folders.clone(), list.clone());
        cx.update(|cx| {
            let then = move |window, _: &mut gpui_kit::App| *then.borrow_mut() = window;
            PluginsWindow::open(None, folders, Some(list), then, cx);
        });
        cx.run_until_parked();
        let window = opened.borrow().unwrap();
        VisualTestContext::from_window(window.into(), cx)
    };
    let mut first = open(cx);
    until(&mut first, "the list", |cx| {
        cx.debug_bounds("plugin-install-0").is_some()
    });
    click(&mut first, "plugin-install-0");
    until(&mut first, "it to run", |cx| says(&app, cx, "hello"));
    assert!(first.debug_bounds("plugin-update-0").is_none());

    // The app is updated, and what it ships asks for more.
    ship(&notes, "2.0", "goodbye", "permissions = ['chats.suggest']");
    let mut window = open(cx);
    let cx = &mut window;
    until(cx, "the update", |cx| {
        cx.debug_bounds("plugin-update-0").is_some()
    });
    assert!(cx.debug_bounds("plugin-news").is_some());
    click(cx, "plugin-update-0");
    until(cx, "the question", |cx| {
        cx.debug_bounds("plugins-yes").is_some()
    });
    click(cx, "plugins-no");
    until(cx, "the button again", |cx| {
        cx.debug_bounds("plugin-update-0").is_some()
    });
    assert!(says(&app, cx, "hello"));
    click(cx, "plugin-update-0");
    until(cx, "the question", |cx| {
        cx.debug_bounds("plugins-yes").is_some()
    });
    click(cx, "plugins-yes");
    until(cx, "the new version to run", |cx| says(&app, cx, "goodbye"));
    until(cx, "the button to go", |cx| {
        cx.debug_bounds("plugin-update-0").is_none()
    });

    click(cx, "plugin-more-0");
    click(cx, "plugin-back-0");
    until(cx, "the old version to run", |cx| says(&app, cx, "hello"));
    until(cx, "it to be offered again", |cx| {
        cx.debug_bounds("plugin-update-0").is_some()
    });
    assert!(cx.debug_bounds("plugins-problem").is_none());
}
