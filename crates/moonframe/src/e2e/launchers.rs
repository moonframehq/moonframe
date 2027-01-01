//! An installed launcher's window (`app:launcher`): it stands alone, so it
//! stays when the main window closes, opens with none, and gives the app its
//! main window back when asked.

use {super::*, crate::launchers::Installed, moonframe_core::Data};

const SHELL: &str = r##"
return mod {
	init = function(previous) return previous or { log = "" } end,
	update = function(state, msg)
		logged(state, msg)
		if msg == "grow" then return state, { { to = "app:grow", msg = { width = 1500, height = 900 } } } end
		if msg == "close" then return state, { { to = "app:command", msg = "close-window" } } end
	end,
	view = function(state, app)
		return shell(state, ui.text(`hidden {app.window.hidden}`))
	end,
}
"##;

const SITE: &str = r#"
return mod {
	init = function() return { n = 0 } end,
	update = function(state) state.n += 1 end,
	view = function(state, props) return ui.text(`count {state.n}`) end,
}
"#;

const PAGE: &str = "site#page";

fn with_site() -> TempDir {
    let dir = folder(SHELL);
    let site = dir.path().join("mods/site");
    std::fs::create_dir_all(&site).unwrap();
    std::fs::write(site.join("main.luau"), SITE).unwrap();
    dir
}

fn installed(of: &str) -> Installed {
    serde_json::from_value(serde_json::json!({
        "mod": of, "id": "page", "props": { "alone": true }, "size": [600., 400.],
        "name": "Site", "path": "/nowhere",
    }))
    .unwrap()
}

/// What the module `name` draws.
fn drawn(app: &Entity<MoonframeApp>, name: &str, cx: &TestAppContext) -> String {
    app.read_with(cx, |app, _| {
        format!("{:?}", app.workspace.slot(name).unwrap().view())
    })
}

fn send(app: &Entity<MoonframeApp>, to: &str, msg: &str, cx: &mut TestAppContext) {
    app.update(cx, |app, cx| app.deliver(to, Data::from(msg), cx));
    cx.run_until_parked();
}

fn windows(cx: &mut TestAppContext) -> Vec<gpui_kit::AnyWindowHandle> {
    cx.update(|cx| cx.windows())
}

fn close(window: gpui_kit::AnyWindowHandle, cx: &mut TestAppContext) {
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn it_goes_on_without_the_main_window_and_gets_it_back(cx: &mut TestAppContext) {
    let window = open_in(cx, with_site());
    let app = window.app.clone();
    let cx = &mut window.cx.cx.clone();
    let main = windows(cx)[0];
    let opened = app.update(cx, |app, cx| app.open_installed(&installed("site"), cx));
    cx.run_until_parked();
    assert!(opened);
    assert_eq!(windows(cx).len(), 2);
    assert!(drawn(&app, "shell", cx).contains("hidden false"));
    send(&app, "shell", "before", cx);

    close(main, cx);
    let alone = windows(cx);
    assert_eq!(alone.len(), 1, "it stays");
    assert_eq!(
        app.read_with(cx, |app, _| app.main_window_id()),
        alone[0].window_id()
    );
    assert!(drawn(&app, "shell", cx).contains("hidden true"));
    send(&app, PAGE, "more", cx);
    assert!(drawn(&app, PAGE, cx).contains("count 1"));
    // The shell's own window is not this one: it neither grows nor closes it.
    let size = |window: gpui_kit::AnyWindowHandle, cx: &mut TestAppContext| {
        window
            .update(cx, |_, window, _| window.bounds().size)
            .unwrap()
    };
    let before = size(alone[0], cx);
    send(&app, "shell", "grow", cx);
    send(&app, "shell", "close", cx);
    assert_eq!(windows(cx).len(), 1);
    assert_eq!(size(alone[0], cx), before);
    // What reaches the app still does.
    let front = cx.update(|cx| crate::app::main_windows(cx));
    assert_eq!(front, std::slice::from_ref(&app));

    // Asked for twice, the main window opens once, as it was.
    cx.update(|cx| {
        crate::app::open_main_window(cx);
        crate::app::open_main_window(cx);
    });
    cx.run_until_parked();
    assert_eq!(windows(cx).len(), 2);
    assert_ne!(
        app.read_with(cx, |app, _| app.main_window_id()),
        alone[0].window_id()
    );
    // With the room asked for meanwhile.
    let main = windows(cx).into_iter().find(|window| *window != alone[0]);
    let main = size(main.unwrap(), cx);
    assert!(main.width >= px(1500.), "{main:?}");
    assert_eq!(size(alone[0], cx), before);
    let shell = drawn(&app, "shell", cx);
    assert!(
        shell.contains("before") && shell.contains("hidden false"),
        "{shell}"
    );

    // With its main window there, the app loses nothing as the other closes.
    close(alone[0], cx);
    assert_eq!(windows(cx).len(), 1);
    assert_eq!(cx.update(|cx| crate::app::main_windows(cx)).len(), 1);
}

#[gpui_kit::test]
fn opened_again_it_is_raised_and_one_gone_opens_nothing(cx: &mut TestAppContext) {
    let window = open_in(cx, with_site());
    let app = window.app.clone();
    let cx = &mut window.cx.cx.clone();
    for _ in 0..2 {
        assert!(app.update(cx, |app, cx| app.open_installed(&installed("site"), cx)));
        cx.run_until_parked();
    }
    assert_eq!(windows(cx).len(), 2);
    assert!(!app.update(cx, |app, cx| app.open_installed(&installed("gone"), cx)));
    cx.run_until_parked();
    assert_eq!(windows(cx).len(), 2);
}

#[gpui_kit::test]
fn the_app_starts_in_it_with_no_main_window(cx: &mut TestAppContext) {
    let dir = with_site();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::actions::bind_keys(cx);
    });
    let _shutdown = TestAppShutdown(cx.clone());
    let start = |cx: &mut TestAppContext| {
        let workspace = Workspace::open(dir.path(), false);
        let chrome = workspace.chrome();
        let folders = Folders {
            builtin: dir.path().to_owned(),
            host: None,
            user: None,
            profile: None,
            bundled: None,
        };
        let backends = Arc::new(Backends::for_app("e2e"));
        let views = Registry::default();
        cx.update(|cx| {
            let launch = Launch {
                view_diagnostics: None,
                entries: Default::default(),
                providers: Default::default(),
                folders: folders.clone(),
                backends: backends.clone(),
                views: views.clone(),
                chrome,
                windows: Default::default(),
            };
            Hub::install(&workspace, Natives::default(), launch, cx);
        });
        crate::app::Start {
            workspace,
            chrome,
            folders,
            backends,
            views,
        }
    };
    let first = start(cx);
    let first = cx
        .update(|cx| crate::app::start_away(first, &installed("gone"), |_, _| {}, cx))
        .expect("one that is gone gives the start back");
    assert!(windows(cx).is_empty());
    let left = cx.update(|cx| {
        crate::app::start_away(*first, &installed("site"), |opened, _| opened.unwrap(), cx)
    });
    assert!(left.is_none());
    cx.run_until_parked();
    assert_eq!(windows(cx).len(), 1);
    let app = cx.update(|cx| crate::app::main_windows(cx))[0].clone();
    assert!(drawn(&app, "shell", cx).contains("hidden true"));
    assert!(app.read_with(cx, |app, _| app.mod_window_handle(PAGE).is_some()));

    cx.update(crate::app::open_main_window);
    cx.run_until_parked();
    assert_eq!(windows(cx).len(), 2);
    assert!(drawn(&app, "shell", cx).contains("hidden false"));
    for window in windows(cx) {
        close(window, cx);
    }
    assert!(windows(cx).is_empty());
}
