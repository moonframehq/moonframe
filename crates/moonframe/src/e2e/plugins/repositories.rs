//! A plugin repository, added by its address in the Plugins window.

use super::*;

const PLUGINS: &str = r#"{
    "name": "Acme",
    "plugins": [
        { "folder": "clock", "title": "Clock", "description": "The time" },
        { "folder": "tally", "title": "Tally", "description": "Counts",
          "miniature": { "mark": [{ "icon": { "name": "clock", "ink": "foreground" } }] } }
    ]
}"#;

fn commit(folder: &Path) {
    for args in [&["add", "-A"][..], &["commit", "-qm", "Next"]] {
        let done = std::process::Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(folder)
            .status();
        assert!(done.unwrap().success(), "git {args:?}");
    }
}

#[gpui_kit::test]
fn a_repository_is_added_and_its_plugins_installed_one_by_one(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let list = elsewhere.path().join("plugins.json");
    fs::write(&list, LIST).unwrap();
    let acme = elsewhere.path().join("acme");
    package(&acme.join("clock"), "clock");
    package(&acme.join("tally"), "tally");
    fs::write(acme.join("moonframe-plugins.json"), PLUGINS).unwrap();
    let made = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&acme)
        .status();
    assert!(made.unwrap().success());
    commit(&acme);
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
    let open = |cx: &mut TestAppContext| {
        let opened = Rc::new(RefCell::new(None));
        let (then, folders, list) = (opened.clone(), folders.clone(), list.clone());
        cx.update(|cx| {
            let keep = move |window, _: &mut gpui_kit::App| *then.borrow_mut() = window;
            PluginsWindow::open(None, folders, Some(list), keep, cx);
        });
        cx.run_until_parked();
        let window = opened.borrow().unwrap();
        VisualTestContext::from_window(window.into(), cx)
    };
    let mut first = open(cx);
    let cx = &mut first;
    until(cx, "the list", |cx| {
        cx.debug_bounds("plugin-install-0").is_some()
    });

    // Adding it asks nothing, as nothing of it runs.
    click(cx, "plugins-add");
    cx.simulate_input(acme.to_str().unwrap());
    cx.simulate_keystrokes("enter");
    until(cx, "its plugins", |cx| {
        cx.debug_bounds("plugin-install-1001").is_some()
    });
    assert!(cx.debug_bounds("plugins-problem").is_none());
    assert!(cx.debug_bounds("plugins-yes").is_none());
    let tally = "plugin-picture-repository/local/acme/tally";
    assert!(cx.debug_bounds(tally).is_some());
    assert!(!runs(&app, cx, "clock") && !runs(&app, cx, "tally"));

    // Installing one does ask, and brings that one alone.
    until(cx, "the change to end", |cx| {
        click(cx, "plugin-install-1000");
        cx.debug_bounds("plugins-yes").is_some() || cx.debug_bounds("plugin-installing").is_some()
    });
    until(cx, "the question", |cx| {
        cx.debug_bounds("plugins-yes").is_some()
    });
    click(cx, "plugins-yes");
    until(cx, "clock to run", |cx| runs(&app, cx, "clock"));
    assert!(!runs(&app, cx, "tally"));
    until(cx, "its row to move", |cx| {
        cx.debug_bounds("plugin-more-0").is_some()
            && cx.debug_bounds("plugin-install-1000").is_none()
    });

    // What was pushed since shows once asked for.
    package(&acme.join("words"), "words");
    let more = PLUGINS.replace(
        r#""plugins": ["#,
        r#""plugins": [{ "folder": "words", "title": "Words" },"#,
    );
    fs::write(acme.join("moonframe-plugins.json"), more).unwrap();
    commit(&acme);
    click(cx, "plugins-repository-0");
    click(cx, "plugins-repository-fetch-0");
    until(cx, "the new one", |cx| {
        cx.debug_bounds("plugin-install-1002").is_some()
    });

    // Without the repository, its plugin still runs.
    click(cx, "plugins-repository-0");
    click(cx, "plugins-repository-remove-0");
    click(cx, "plugins-yes");
    until(cx, "it to go", |cx| {
        cx.debug_bounds("plugins-repository-0").is_none()
    });
    assert!(runs(&app, cx, "clock"));
    assert!(cx.debug_bounds("plugin-more-0").is_some());

    // Import the same catalog outside this already open Plugins window.
    #[cfg(feature = "mcp-servers")]
    {
        packages::repositories::register(user.path(), &[acme.display().to_string()], false)
            .unwrap();
        cx.update(|_, cx| cx.set_global(crate::plugins_window::CatalogsImported));
        until(cx, "imported catalog in the existing window", |cx| {
            cx.debug_bounds("plugins-repository-0").is_some()
                && cx.debug_bounds("plugin-install-1002").is_some()
        });
    }
}
