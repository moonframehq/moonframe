//! The Plugins window, driven by clicks: what it lists, and that turning a
//! plugin off or removing it lays the app over again.

// keep-sorted start
mod frames;
#[cfg(all(feature = "connections", not(feature = "sealed")))]
mod in_settings;
mod made;
mod repositories;
mod rivals;
mod unasked;
mod updates;
mod welcome;
// keep-sorted end

use {
    super::folder,
    crate::{
        app::{
            Hub, Launch, MoonframeApp, main_windows,
            plugins::{lay_over_read, packages_changed, read_ahead},
        },
        backends::Backends,
        hosted::Registry,
        open_main_window, packages,
        plugins_window::PluginsWindow,
    },
    gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext},
    moonframe_core::{
        Workspace,
        entries::{Entries, RootPolicy},
    },
    moonframe_packages::paths::Folders,
    moonframe_providers::Natives,
    std::{
        cell::RefCell,
        fs,
        path::Path,
        rc::Rc,
        sync::Arc,
        time::{Duration, Instant},
    },
};

const SHELL: &str = r#"
return mod { view = function() return ui.region "right" end }
"#;
const LIST: &str = r#"{ "plugins": [
    { "repository": "someone/clock", "commit": "0123456789abcdef0123456789abcdef01234567",
      "apps": ["moonframe"], "title": "Clock", "description": "The time, beside the chat" },
    { "repository": "someone/other", "commit": "0123456789abcdef0123456789abcdef01234567",
      "apps": ["another-app"], "title": "Other", "description": "For another app" }
] }"#;

fn package(folder: &Path, name: &str) {
    let dir = folder.join("mods").join(name);
    fs::create_dir_all(&dir).unwrap();
    let main = r#"return mod { region = "right", view = function() return ui.text "hi" end }"#;
    fs::write(dir.join("main.luau"), main).unwrap();
}

fn runs(app: &Entity<MoonframeApp>, cx: &mut VisualTestContext, name: &str) -> bool {
    app.read_with(cx, |app, _| app.workspace.slot(name).is_some())
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("no `{selector}` in the window"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

/// Waits for a change made on the window's own thread. It reads files on
/// another first, which can take many seconds beside the rest of the suite.
fn until(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("still waiting: {what}");
}

/// Starts the app over `folders`, with one main window.
fn launch(folders: &Folders, cx: &mut TestAppContext) -> (Entity<Hub>, Entries) {
    let entries = Entries::default();
    let hub = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::actions::bind_keys(cx);
        let workspace = Workspace::open(folders.roots(), false);
        let hub = Hub::install(
            &workspace,
            Natives::default(),
            Launch {
                view_diagnostics: None,
                entries: entries.clone(),
                providers: Default::default(),
                folders: folders.clone(),
                backends: Arc::new(Backends::for_app("e2e")),
                views: Registry::default(),
                chrome: workspace.chrome(),
                windows: Default::default(),
            },
            cx,
        );
        open_main_window(cx);
        hub
    });
    (hub, entries)
}

#[gpui_kit::test]
fn plugins_are_listed_turned_off_and_removed(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let plugin = tempfile::tempdir().unwrap();
    let threads = plugin.path().join("threads");
    package(&threads, "threads");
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
    assert!(runs(&app, cx, "threads"));

    // Only the plugin for this app, offered to install.
    until(cx, "the list", |cx| {
        cx.debug_bounds("plugin-install-0").is_some()
    });
    assert!(cx.debug_bounds("plugin-install-1").is_none());

    // Its view is its icon; the one not installed has none in the list.
    assert!(cx.debug_bounds("plugin-picture-local/threads").is_some());
    let clock = "plugin-picture-github.com/someone/clock";
    assert!(cx.debug_bounds(clock).is_none());

    until(cx, "how much disk space it takes", |cx| {
        cx.debug_bounds("plugin-space-0").is_some()
    });

    click(cx, "plugin-on-0");
    until(cx, "threads to stop", |cx| !runs(&app, cx, "threads"));
    // The row shows the change in the same step, so the next click undoes it.
    click(cx, "plugin-on-0");
    until(cx, "threads to run again", |cx| runs(&app, cx, "threads"));

    // Removing asks; no leaves it, by the button and by Escape.
    click(cx, "plugin-more-0");
    click(cx, "plugin-remove-0");
    assert!(cx.debug_bounds("plugins-yes").is_some());
    click(cx, "plugins-no");
    assert!(cx.debug_bounds("plugins-yes").is_none());
    click(cx, "plugin-more-0");
    click(cx, "plugin-remove-0");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("plugins-yes").is_none());
    assert!(runs(&app, cx, "threads"));

    click(cx, "plugin-more-0");
    click(cx, "plugin-remove-0");
    click(cx, "plugins-yes");
    until(cx, "threads to go", |cx| !runs(&app, cx, "threads"));
    until(cx, "its row to go", |cx| {
        cx.debug_bounds("plugin-more-0").is_none()
    });
    assert!(cx.debug_bounds("plugins-problem").is_none());
    // A linked folder is the user's: it stays.
    assert!(threads.join("mods/threads/main.luau").exists());

    // Any repository can be added by its address, once the user says so.
    let mine = plugin.path().join("mine");
    package(&mine, "mine");
    for args in [&["init", "-q"][..], &["add", "-A"], &[
        "commit", "-qm", "First",
    ]] {
        let done = std::process::Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(&mine)
            .status();
        assert!(done.unwrap().success(), "git {args:?}");
    }
    click(cx, "plugins-add");
    cx.simulate_input("nonsense");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("plugins-refused").is_some());
    click(cx, "plugins-no");
    click(cx, "plugins-add");
    cx.simulate_input(mine.to_str().unwrap());
    cx.simulate_keystrokes("enter");
    until(cx, "the question", |cx| {
        cx.debug_bounds("plugins-yes").is_some()
    });
    // Enter again, still in the field, is no yes to that question.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("plugins-yes").is_some());
    assert!(!runs(&app, cx, "mine"));
    click(cx, "plugins-yes");
    until(cx, "mine to run", |cx| runs(&app, cx, "mine"));
}

#[gpui_kit::test]
fn every_main_window_shares_one_plugins_window(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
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
    cx.update(open_main_window);
    cx.run_until_parked();
    let apps = cx.update(|cx| main_windows(cx));
    let [first, second] = &apps[..] else {
        panic!("two main windows");
    };
    let before = cx.windows().len();
    for app in [first, second, first] {
        app.update(cx, |app, cx| app.show_plugins_in(Some(list.clone()), cx));
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), before + 1);
    }
}

#[gpui_kit::test]
async fn what_was_read_for_a_change_outlives_a_window_but_not_a_permission(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let folders = Folders {
        builtin: dir.path().to_owned(),
        host: None,
        user: Some(user.path().to_owned()),
        profile: None,
        bundled: None,
    };
    let (hub, entries) = launch(&folders, cx);
    cx.run_until_parked();
    cx.update(open_main_window);
    cx.run_until_parked();

    let plugin = tempfile::tempdir().unwrap();
    let sample = plugin.path().join("sample");
    package(&sample, "threads");
    let provider = sample.join("providers/sample");
    fs::create_dir_all(&provider).unwrap();
    let manifest = "kind = 'static'\nfile = 'sample.json'\nstart = 'always'";
    fs::write(provider.join("provider.toml"), manifest).unwrap();
    fs::write(provider.join("sample.json"), "{}").unwrap();
    packages::link(user.path(), sample.to_str().unwrap(), &|_| Ok(())).unwrap();

    // The first window closes while the files are read.
    let ahead = cx.update(|cx| read_ahead(folders.clone(), cx)).unwrap();
    let ahead = ahead.await;
    let first = cx.windows()[0];
    let _ = first.update(cx, |_, window, _| window.remove_window());
    cx.run_until_parked();
    let left = cx.update(|cx| main_windows(cx));
    assert_eq!(left.len(), 1);
    let runs = |cx: &mut TestAppContext| {
        let provider = hub.read_with(cx, |hub, _| hub.runs_provider("sample"));
        let shown = left[0].read_with(cx, |app, _| app.workspace.slot("threads").is_some());
        (provider, shown)
    };
    assert_eq!(runs(cx), (false, false));
    assert!(cx.update(|cx| lay_over_read(ahead, cx)));
    assert_eq!(runs(cx), (true, true));

    // The host changes what it allows while they are read: what was read
    // under the old terms changes nothing.
    let list = user.path().join(packages::FILE);
    let on = fs::read(&list).unwrap();
    packages::plugins::set_enabled(user.path(), "local/sample", false).unwrap();
    let off = fs::read(&list).unwrap();
    let ahead = cx.update(|cx| read_ahead(folders.clone(), cx));
    let ahead = ahead.unwrap().await;
    let outside = tempfile::tempdir().unwrap();
    let policy = RootPolicy::default();
    entries.add_root("host", outside.path(), policy).unwrap();
    let notes = outside.path().join("notes");
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join("main.luau"), SHELL).unwrap();
    entries.add_entry("host", "notes", &notes).unwrap();
    assert!(!cx.update(|cx| lay_over_read(ahead, cx)));
    assert_eq!(runs(cx), (true, true));

    // A slow read, such as the watcher's, ends after the package was turned
    // off: it does not start it again.
    fs::write(&list, on).unwrap();
    let older = cx.update(|cx| read_ahead(folders.clone(), cx)).unwrap();
    let older = older.await;
    fs::write(&list, off).unwrap();
    packages_changed(folders, false, &mut cx.to_async()).await;
    assert_eq!(runs(cx), (false, false));
    assert!(!cx.update(|cx| lay_over_read(older, cx)));
    assert_eq!(runs(cx), (false, false));
}

/// The answers are read off the window's thread as the file changes, and
/// the window then draws with them; other changes to the layers read none.
#[cfg(all(unix, feature = "markdown", feature = "studio"))]
#[gpui_kit::test]
fn an_open_window_hears_which_components_a_package_may_replace(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let plugin = tempfile::tempdir().unwrap();
    let looks = plugin.path().join("looks");
    package(&looks, "looks");
    // The app draws a `card` of its own.
    fs::create_dir(looks.join("components")).unwrap();
    fs::copy(
        dir.path().join("components/card.luau"),
        looks.join("components/card.luau"),
    )
    .unwrap();
    packages::link(user.path(), looks.to_str().unwrap(), &|_| Ok(())).unwrap();
    let folders = Folders {
        builtin: dir.path().to_owned(),
        host: None,
        user: Some(user.path().to_owned()),
        profile: None,
        bundled: None,
    };
    launch(&folders, cx);
    cx.run_until_parked();
    let (app, window) = cx.update(|cx| {
        let app = main_windows(cx).pop().unwrap();
        (app, cx.windows().pop().unwrap())
    });
    let mut cx = VisualTestContext::from_window(window, cx);
    let cx = &mut cx;
    let layer = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let roots = app.workspace.roots();
            let card = roots.entries("components", "luau").remove("card").unwrap();
            let layer = roots.layers().find(|layer| card.starts_with(layer));
            layer.unwrap().to_owned()
        })
    };
    assert_eq!(layer(cx), dir.path(), "nobody agreed to the package's");

    let answers = user.path().join(packages::REPLACES_FILE);
    let _watched = app.update(cx, |app, cx| {
        app.watch_source_reload(answers.clone(), cx).unwrap()
    });
    let package = app.read_with(cx, |app, _| {
        let mut layers = app.workspace.roots().layers();
        layers
            .find(|layer| layer.ends_with("looks"))
            .unwrap()
            .to_owned()
    });
    let place = moonframe_providers::place(user.path(), &package);
    fs::write(&answers, format!("[replaces]\n{place:?} = [\"card\"]\n")).unwrap();
    until(cx, "the package's card", |cx| {
        // The burst of changes settles on the test's clock.
        cx.executor().advance_clock(Duration::from_secs(1));
        layer(cx) == package
    });

    // Watched no longer (tests watch once), so nothing says this changed:
    // laying over the registered entries keeps the layers there are.
    fs::remove_file(&answers).unwrap();
    app.update(cx, |app, cx| assert!(!app.reload_entries(cx)));
    assert_eq!(layer(cx), package);
}

#[gpui_kit::test]
fn bundled_plugins_appear_even_when_reviewed_list_is_empty_and_install_live(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let root = tempfile::tempdir().unwrap();
    packages::git_init(root.path()).unwrap();
    let builtin = root.path().join("app");
    fs::create_dir_all(&builtin).unwrap();
    fs::write(builtin.join("main.luau"), SHELL).unwrap();
    let shipped = root.path().join("plugins/notes");
    package(&shipped, "notes");
    fs::write(
        shipped.join("moonframe.toml"),
        "[plugin]\ntitle = \"Notes\"\ndescription = \"Scratchpad\"\nminiature = '{\"mark\":[{\"icon\":{\"name\":\"file-text\",\"ink\":\"muted-foreground\"}}]}'\n",
    )
    .unwrap();
    fs::write(
        builtin.join("plugins.toml"),
        "plugins = [\"../plugins/notes\"]\n",
    )
    .unwrap();
    let user = tempfile::tempdir().unwrap();
    let empty_list = root.path().join("plugins.json");
    fs::write(&empty_list, r#"{ "plugins": [] }"#).unwrap();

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
    assert!(!runs(
        &app,
        &mut VisualTestContext::from_window(cx.update(|cx| cx.windows().pop().unwrap()), cx,),
        "notes"
    ));

    let opened = Rc::new(RefCell::new(None));
    let then = opened.clone();
    cx.update(|cx| {
        PluginsWindow::open(
            None,
            folders,
            Some(empty_list),
            move |window, _| *then.borrow_mut() = window,
            cx,
        );
    });
    cx.run_until_parked();
    let window = opened.borrow().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let cx = &mut cx;

    until(cx, "bundled Notes in Available", |cx| {
        cx.debug_bounds("plugin-install-0").is_some()
    });
    assert!(cx.debug_bounds("plugin-picture-bundled/notes").is_some());

    click(cx, "plugin-install-0");
    until(cx, "notes to run", |cx| runs(&app, cx, "notes"));
    assert!(cx.debug_bounds("plugin-install-0").is_none());
    assert!(cx.debug_bounds("plugin-on-0").is_some());

    click(cx, "plugin-more-0");
    click(cx, "plugin-remove-0");
    click(cx, "plugins-yes");
    until(cx, "notes to stop", |cx| !runs(&app, cx, "notes"));
    until(cx, "notes back in Available", |cx| {
        cx.debug_bounds("plugin-install-0").is_some()
    });
}

const SETTINGS: &str = r#"
return mod {
	region = "settings",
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
fn a_plugins_settings_open_from_its_row_and_go_with_its_switch(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let plugins = tempfile::tempdir().unwrap();
    for name in ["plain", "threads"] {
        let plugin = plugins.path().join(name);
        package(&plugin, name);
        if name == "threads" {
            package(&plugin, "threads-page");
            fs::write(plugin.join("mods/threads-page/main.luau"), SETTINGS).unwrap();
        }
        packages::link(user.path(), plugin.to_str().unwrap(), &|_| Ok(())).unwrap();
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
    let then = opened.clone();
    let owner = app.clone();
    cx.update(|cx| {
        PluginsWindow::open(
            Some(owner),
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
    until(cx, "the plugins", |cx| {
        cx.debug_bounds("plugin-on-1").is_some()
    });
    // Only the one that brings a page has the button, and it is no page of
    // the app's own.
    assert!(cx.debug_bounds("plugin-settings-0").is_none());
    #[cfg(feature = "connections")]
    assert!(app.read_with(cx, |app, _| app.settings_pages().is_empty()));

    click(cx, "plugin-settings-1");
    click(cx, "page");
    let clicks = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let state = app.workspace.slot("threads-page").unwrap().state();
            state.unwrap().unwrap().get("clicks").cloned()
        })
    };
    assert_eq!(clicks(cx), Some(1.into()));
    // The host's header is over it, and it stays under that.
    let header = cx.debug_bounds("plugin-page-header").unwrap();
    assert!(cx.debug_bounds("page").unwrap().top() >= header.bottom());

    // Off, its header stays to turn it on again.
    click(cx, "plugin-on-1");
    until(cx, "the page to go", |cx| {
        !runs(&app, cx, "threads-page") && cx.debug_bounds("page").is_none()
    });
    assert!(cx.debug_bounds("plugin-page-header").is_some());
    click(cx, "plugin-on-1");
    until(cx, "the page to come back", |cx| {
        cx.debug_bounds("page").is_some()
    });

    click(cx, "plugin-page-back");
    assert!(cx.debug_bounds("plugin-page-header").is_none());
    assert!(cx.debug_bounds("plugin-settings-1").is_some());

    // Removed from its page, the list is back.
    click(cx, "plugin-settings-1");
    click(cx, "plugin-more-1");
    click(cx, "plugin-remove-1");
    click(cx, "plugins-yes");
    until(cx, "the list", |cx| {
        cx.debug_bounds("plugin-page-header").is_none() && cx.debug_bounds("plugin-on-0").is_some()
    });
}

/// A plugin asks for its page with `app:window`, which can come before
/// Settings has read what is installed.
#[cfg(all(feature = "connections", not(feature = "sealed")))]
#[gpui_kit::test]
fn a_plugins_settings_open_by_the_name_of_their_mod(cx: &mut TestAppContext) {
    use crate::settings_window::Page;

    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let plugins = tempfile::tempdir().unwrap();
    let threads = plugins.path().join("threads");
    package(&threads, "threads");
    package(&threads, "threads-page");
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
    app.update(cx, |app, cx| {
        assert_eq!(app.settings_page("threads"), None);
        let page = app.settings_page("threads-page").unwrap();
        assert_eq!(page, Page::PluginSettings("threads-page".into()));
        app.show_plugins_in(Some(list), cx);
        app.show_settings(page, cx);
    });
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 2);
    let main = app.read_with(cx, |app, _| app.main_window_id());
    let settings = *windows.iter().find(|w| w.window_id() != main).unwrap();
    let mut cx = VisualTestContext::from_window(settings, cx);
    let cx = &mut cx;
    until(cx, "the page", |cx| cx.debug_bounds("page").is_some());
    // Another page ends it, and Plugins is the list again.
    click(cx, "settings-Connections");
    assert!(cx.debug_bounds("page").is_none());
    click(cx, "settings-Plugins");
    assert!(cx.debug_bounds("plugin-settings-0").is_some());
}

/// A page whose layers reach as far as they can, and that wants every `a`;
/// `b` leaves only a small one, which still wants it.
const GREEDY: &str = r#"
return mod {
	region = "settings",
	subscribe = { "app/window" },
	init = function() return { heard = 0, clicks = 0, small = false } end,
	update = function(state, msg)
		if msg.topic then state.width, state.active = msg.value.width, msg.value.active
		elseif msg == "heard" then state.heard += 1
		elseif msg == "small" then state.small = true
		else state.clicks += 1 end
		return state
	end,
	view = function(state)
		local keys = { a = "heard", b = "small" }
		local side = if state.small then 20 else 900
		return ui.column {
			grow = true,
			ui.popover {
				open = not state.small, side = "top",
				ui.text "anchor",
				content = ui.row { class = "tall", msg = "click", width = side, height = side, ui.text "over" },
			},
			ui.overlay {
				open = true, backdrop = not state.small, keys = keys, place = "bottom-start",
				width = side, height = side,
				content = ui.row { class = "wide", msg = "click", width = side, height = side, ui.text "." },
			},
		}
	end,
}
"#;

/// What the Plugins window with one plugin runs from.
struct Installed {
    app: Entity<MoonframeApp>,
    window: gpui_kit::WindowHandle<gpui_kit::component::Root>,
    _dirs: [tempfile::TempDir; 3],
}

/// The Plugins window over the plugin `greedy`, whose one mod is its page of
/// settings, drawn by `main`.
fn with_settings_page(cx: &mut TestAppContext, main: &str) -> Installed {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let plugins = tempfile::tempdir().unwrap();
    let greedy = plugins.path().join("greedy");
    package(&greedy, "greedy");
    fs::write(greedy.join("mods/greedy/main.luau"), main).unwrap();
    packages::link(user.path(), greedy.to_str().unwrap(), &|_| Ok(())).unwrap();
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
    let then = opened.clone();
    let owner = app.clone();
    cx.update(|cx| {
        PluginsWindow::open(
            Some(owner),
            folders,
            Some(list),
            move |window, _| *then.borrow_mut() = window,
            cx,
        );
    });
    cx.run_until_parked();
    let window = opened.borrow().unwrap();
    Installed {
        app,
        window,
        _dirs: [dir, user, plugins],
    }
}

#[gpui_kit::test]
fn a_plugins_page_keeps_off_the_hosts_header_questions_and_keys(cx: &mut TestAppContext) {
    let installed = with_settings_page(cx, GREEDY);
    let app = installed.app.clone();
    let mut cx = VisualTestContext::from_window(installed.window.into(), cx);
    let cx = &mut cx;
    let count = |cx: &mut VisualTestContext, key: &str| {
        app.read_with(cx, |app, _| {
            let state = app.workspace.slot("greedy").unwrap().state();
            state.unwrap().unwrap().get(key).cloned().unwrap()
        })
    };
    until(cx, "the plugin", |cx| {
        cx.debug_bounds("plugin-settings-0").is_some()
    });
    click(cx, "plugin-settings-0");
    until(cx, "the overlay", |cx| cx.debug_bounds("wide").is_some());
    cx.simulate_keystrokes("a");
    assert_eq!(count(cx, "heard"), 1.into());

    // The header takes its own clicks, under layers that would cover it.
    let header = cx.debug_bounds("plugin-page-header").unwrap();
    cx.simulate_click(header.center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(count(cx, "clicks"), 0.into());
    // The page's own clicks still reach them.
    let page = cx.debug_bounds("plugin-page").unwrap();
    cx.simulate_click(page.center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(count(cx, "clicks"), 1.into());

    cx.simulate_keystrokes("b");
    cx.run_until_parked();
    // Nor do its layers draw over the header's menu, however many they are,
    // or hear a key pressed in it.
    click(cx, "plugin-more-0");
    assert!(cx.debug_bounds("plugin-remove-0").is_some());
    assert!(cx.debug_bounds("wide").is_none());
    cx.simulate_keystrokes("a");
    assert_eq!(count(cx, "heard"), 1.into());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("plugin-remove-0").is_none());
    assert!(cx.debug_bounds("wide").is_some());
    click(cx, "plugin-more-0");
    click(cx, "plugin-remove-0");
    // With the question open the plugin draws nothing and hears no key.
    assert!(cx.debug_bounds("plugins-yes").is_some());
    assert!(cx.debug_bounds("wide").is_none());
    assert!(cx.debug_bounds("tall").is_none());
    cx.simulate_keystrokes("a");
    assert_eq!(count(cx, "heard"), 1.into());
    click(cx, "plugins-no");
    assert!(cx.debug_bounds("wide").is_some());

    // Back in the list, what is typed in the search is the host's alone.
    click(cx, "plugin-page-back");
    assert!(cx.debug_bounds("plugin-on-0").is_some());
    cx.simulate_keystrokes("a");
    assert_eq!(count(cx, "heard"), 1.into());
    assert_eq!(count(cx, "clicks"), 1.into());
}

#[gpui_kit::test]
fn a_plugins_page_hears_its_window_change(cx: &mut TestAppContext) {
    let installed = with_settings_page(cx, GREEDY);
    let app = installed.app.clone();
    let mut cx = VisualTestContext::from_window(installed.window.into(), cx);
    let cx = &mut cx;
    let heard = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            let state = app.workspace.slot("greedy").unwrap().state();
            let state = state.unwrap().unwrap();
            let number = state.get("width").and_then(moonframe_core::Data::as_f64);
            (number, state.get("active").cloned())
        })
    };
    until(cx, "the plugin", |cx| {
        cx.debug_bounds("plugin-settings-0").is_some()
    });
    click(cx, "plugin-settings-0");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(610.), gpui_kit::px(500.)));
    assert_eq!(heard(cx), (Some(610.), Some(true.into())));
    cx.deactivate_window();
    assert_eq!(heard(cx), (Some(610.), Some(false.into())));

    // Back in the list, the page is no longer told of this window.
    click(cx, "plugin-page-back");
    let left = heard(cx);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(500.)));
    assert_eq!(heard(cx), left);
}

#[gpui_kit::test]
fn a_plugin_of_only_settings_is_not_waited_on_for_a_picture(cx: &mut TestAppContext) {
    // One with a view that is still empty is.
    let empty = "return mod { region = \"right\", view = function() return ui.column {} end }";
    for (main, waits) in [(GREEDY, false), (empty, true)] {
        let installed = with_settings_page(cx, main);
        let app = installed.app.clone();
        let mut cx = VisualTestContext::from_window(installed.window.into(), cx);
        until(&mut cx, "the plugin", |cx| {
            cx.debug_bounds("plugin-on-0").is_some()
        });
        app.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let waiting = (installed.window).read_with(&cx, |root, cx| {
            let plugins = root.view().clone().downcast::<PluginsWindow>().unwrap();
            plugins.read(cx).waits_for_pictures()
        });
        assert_eq!(waiting.unwrap(), waits);
    }
}

/// What a frame of the Plugins window costs with its list, then with a
/// plugin's page of settings and its layers. Run in release:
///
///   cargo test --release -p moonframe --lib e2e::plugins::frames -- --ignored --nocapture
#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_plugins_page(cx: &mut TestAppContext) {
    let installed = with_settings_page(cx, GREEDY);
    let mut cx = VisualTestContext::from_window(installed.window.into(), cx);
    let cx = &mut cx;
    println!("the list: {}", super::layers_frame_bench::frames(cx));
    until(cx, "the page", |cx| {
        cx.update(|window, cx| {
            let root = window
                .root::<gpui_kit::component::Root>()
                .flatten()
                .unwrap();
            let plugins = root.read(cx).view().clone();
            let plugins = plugins.downcast::<PluginsWindow>().unwrap();
            plugins.update(cx, |plugins, cx| plugins.open_first(window, cx))
        })
    });
    println!("a page: {}", super::layers_frame_bench::frames(cx));
}
