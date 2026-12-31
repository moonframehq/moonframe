//! The pill offering an update: shown over the app, gone at Later, and back
//! only for a newer release.

use super::*;

const SHELL: &str = r#"
return mod {
    view = function(state) return shell(state, ui.text "app") end,
}"#;

fn release(version: &str) -> crate::update::Release {
    crate::update::Release {
        version: version.to_owned(),
        page: "https://example.com/release".to_owned(),
        asset: None,
        sums: None,
        notes: Vec::new(),
    }
}

fn offer(window: &mut Window<'_>, version: &str) {
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.offer_update(release(version), cx));
    window.settle();
}

fn offered(window: &Window<'_>) -> Vec<Option<String>> {
    window.cx.read(|cx| {
        crate::app::main_windows(cx)
            .iter()
            .map(|app| app.read(cx).offered_update().map(str::to_owned))
            .collect()
    })
}

/// One test, as what was put off is the whole process's.
#[gpui_kit::test]
fn an_update_is_offered_until_later_or_the_other_choice(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    assert!(!window.shows("update-pill"));

    offer(&mut window, "1.2.0");
    assert!(window.shows("update-pill"));

    window.click("update-later");
    assert!(!window.shows("update-pill"));

    // The next hour's check finds the same release.
    offer(&mut window, "1.2.0");
    assert!(!window.shows("update-pill"));

    offer(&mut window, "1.4.0");
    assert!(window.shows("update-pill"));

    // An hourly check that reads less finds an older one, though newer
    // than what runs.
    offer(&mut window, "1.3.0");
    assert_eq!(offered(&window), [Some("1.4.0".to_owned())]);

    // Another window was offered it too: choosing other releases in one
    // takes it back in both.
    window.cx.update(|_, cx| crate::open_main_window(cx));
    window.settle();
    window.cx.update(|_, cx| {
        for app in crate::app::main_windows(cx) {
            app.update(cx, |app, cx| app.offer_update(release("1.4.0"), cx));
        }
    });
    let both = offered(&window);
    assert!(
        both.len() > 1 && both.iter().all(Option::is_some),
        "{both:?}"
    );

    // Later to an older one here leaves the newer one there.
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        app.put_off_update(Some("1.3.0".to_owned()), cx);
    });
    window.settle();
    assert_eq!(offered(&window), both);

    for _ in 0..2 {
        app.update(window.cx, |app, cx| app.toggle_beta_releases(cx));
        window.settle();
        assert!(offered(&window).iter().all(Option::is_none));
    }
    assert!(!window.shows("update-pill"));
}

/// Simple's own button for it, until told to go.
const DRAWS: &str = r#"
local update_button = use "update-button"
return mod {
    init = function() return { drawn = true, log = "" } end,
    update = function(state, msg)
        if msg == "gone" then state.drawn = false end
        return state
    end,
    view = function(state, app)
        return shell(state, ui.column {
            state.drawn and ui.row { update_button { id = "update", update = app.update } },
            ui.column { class = "answer-gone", ui.button { "gone", msg = "gone" } },
        })
    end,
}"#;

/// The app's components with Simple's button beside them.
fn with_simples_button() -> TempDir {
    let dir = folder(DRAWS);
    let apps = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let components = dir.path().join("components");
    std::fs::remove_file(&components).unwrap();
    std::fs::create_dir(&components).unwrap();
    for entry in std::fs::read_dir(apps.join("app/components")).unwrap() {
        let entry = entry.unwrap();
        std::os::unix::fs::symlink(entry.path(), components.join(entry.file_name())).unwrap();
    }
    for name in ["update-button.luau", "whats-new.luau"] {
        std::os::unix::fs::symlink(
            apps.join("apps/simple/components").join(name),
            components.join(name),
        )
        .unwrap();
    }
    dir
}

/// Simple's button takes the place of the pill, opens on the notes, follows a
/// download that can be cancelled, and once it is gone the pill is back.
#[gpui_kit::test]
fn a_shell_draws_the_update_in_place_of_the_pill(cx: &mut TestAppContext) {
    let mut window = open_in(cx, with_simples_button());
    assert!(!window.shows("update-button"));
    let app = window.app.clone();
    let mut found = release("8.1.0");
    found.notes = vec!["Faster".to_owned()];
    app.update(window.cx, |app, cx| app.offer_update(found, cx));
    window.settle();
    assert!(!window.shows("update-pill"));
    assert!(window.shows("update-button"), "{}", window.view());

    window.click("update-button");
    assert!(window.shows("update-card") && window.shows("update-note"));

    // Not for a plugin, or an agent's window, to put off.
    app.update(window.cx, |app, cx| {
        app.update_request("window-1", moonframe_core::Update::Later, cx);
    });
    window.settle();
    assert_eq!(offered(&window), [Some("8.1.0".to_owned())]);

    app.update(window.cx, |app, cx| app.pretend_download(42, cx));
    window.settle();
    assert!(window.shows("update-card") && !window.shows("update-note"));
    let told = |window: &Window<'_>| {
        window
            .cx
            .read(|cx| format!("{:?}", app.read(cx).told_update()))
    };
    assert!(told(&window).contains("Integer(42)"), "{}", told(&window));

    app.update(window.cx, |app, cx| {
        app.update_request("shell", moonframe_core::Update::Cancel, cx);
    });
    window.settle();
    assert_eq!(offered(&window), [Some("8.1.0".to_owned())]);
    assert!(window.shows("update-note"));

    // Once it is all in, it installs.
    app.update(window.cx, |app, cx| {
        app.pretend_download(100, cx);
        app.update_request("shell", moonframe_core::Update::Cancel, cx);
    });
    window.settle();
    assert!(told(&window).contains("installing"), "{}", told(&window));
    assert_eq!(offered(&window), [None]);

    let mut newer = release("8.2.0");
    newer.notes = vec!["Safer".to_owned()];
    app.update(window.cx, |app, cx| {
        app.end_download(cx);
        app.offer_update(newer, cx);
    });
    window.settle();
    assert!(!window.shows("update-pill"));
    window.keys("escape");
    window.click("answer-gone");
    window.settle();
    assert!(window.shows("update-pill") && !window.shows("update-button"));
}

/// Where updates come from, for a copy that can't be replaced: an install
/// fails before it asks the network for anything.
fn nowhere(folder: &TempDir) -> crate::update::Source {
    Folders {
        builtin: folder.path().to_owned(),
        host: None,
        user: None,
        profile: None,
        bundled: None,
    }
    .updates()
    .unwrap()
}

/// What is new shows while nothing is offered, and once seen in one window is
/// gone from all.
#[gpui_kit::test]
fn news_wait_for_the_offer_and_end_in_every_window(cx: &mut TestAppContext) {
    let mut window = open_in(cx, with_simples_button());
    window.cx.update(|_, cx| crate::open_main_window(cx));
    window.settle();
    let told = |window: &Window<'_>| -> Vec<String> {
        window.cx.read(|cx| {
            let apps = crate::app::main_windows(cx);
            let told = apps.iter().map(|app| app.read(cx).told_update());
            told.map(|data| match data.get("step") {
                Some(step) => format!("{step:?}"),
                None => "nothing".to_owned(),
            })
            .collect()
        })
    };
    assert_eq!(told(&window), ["nothing", "nothing"]);

    let source = nowhere(&window._folder);
    window.cx.update(|_, cx| {
        for app in crate::app::main_windows(cx) {
            app.update(cx, |app, cx| app.pretend_news(source.clone(), "0.0.1", cx));
        }
    });
    window.settle();
    assert!(window.shows("update-news-ask"), "{}", window.view());
    let app = window.app.clone();
    let news = window.cx.read(|cx| app.read(cx).told_update());
    assert_eq!(news.get("since"), Some(&"0.0.1".into()));
    assert_eq!(news.get("repo"), Some(&source.repo().into()));

    // An offer goes first. Its card closes with it, and the news are back.
    let mut found = release("9.5.0");
    found.notes = vec!["Faster".to_owned()];
    app.update(window.cx, |app, cx| app.offer_update(found, cx));
    window.settle();
    assert!(!window.shows("update-news-ask"));
    window.click("update-button");
    assert!(window.shows("update-card"));
    app.update(window.cx, |app, cx| {
        app.pretend_download(42, cx);
        app.end_download(cx);
    });
    window.settle();
    assert!(window.shows("update-news-ask"), "{}", window.view());
    let open = window.cx.read(|cx| {
        let slot = app.read(cx).workspace.slot("shell/update-button#update");
        format!("{:?}", slot.and_then(|slot| slot.state()))
    });
    assert!(open.contains("Bool(false)"), "{open}");

    // Not for a plugin, or an agent's window, to put away.
    for (from, left) in [("window-1", "updated"), ("shell", "nothing")] {
        app.update(window.cx, |app, cx| {
            app.update_request(from, moonframe_core::Update::Seen, cx);
        });
        window.settle();
        let told = told(&window);
        assert_eq!(told.len(), 2);
        assert!(told.iter().all(|step| step.contains(left)), "{told:?}");
    }
    assert!(!window.shows("update-news-ask"));
}

/// The card open as an install fails closes with it: the next check's offer
/// shows only the button.
#[gpui_kit::test]
fn a_failed_install_closes_what_was_open(cx: &mut TestAppContext) {
    let mut window = open_in(cx, with_simples_button());
    let app = window.app.clone();
    let source = nowhere(&window._folder);
    let mut found = release("9.1.0");
    found.notes = vec!["Faster".to_owned()];
    app.update(window.cx, |app, cx| app.offer_update(found.clone(), cx));
    window.settle();
    window.click("update-button");
    assert!(window.shows("update-card"));

    let taken = found.clone();
    app.update(window.cx, |app, cx| app.install_update(taken, source, cx));
    window.settle();
    assert_eq!(window.cx.opened_url().as_deref(), Some(found.page.as_str()));
    assert!(!window.shows("update-button"));

    app.update(window.cx, |app, cx| app.offer_update(found, cx));
    window.settle();
    assert!(window.shows("update-button"), "{}", window.view());
    // Not by what is drawn: the card may still be fading out.
    let state = window.cx.read(|cx| {
        let slot = app.read(cx).workspace.slot("shell/update-button#update");
        format!("{:?}", slot.and_then(|slot| slot.state()))
    });
    assert!(state.contains("Bool(false)"), "{state}");
}

/// Cancelled for real, it is offered again and nothing of it goes on.
#[gpui_kit::test]
fn a_cancelled_install_is_offered_again(cx: &mut TestAppContext) {
    let mut window = open_in(cx, with_simples_button());
    let app = window.app.clone();
    let source = nowhere(&window._folder);
    app.update(window.cx, |app, cx| {
        app.install_update(release("9.2.0"), source, cx);
        app.update_request("shell", moonframe_core::Update::Cancel, cx);
    });
    window.settle();
    assert_eq!(offered(&window), [Some("9.2.0".to_owned())]);
    assert_eq!(window.cx.opened_url(), None);
}

/// Closing the window it was asked in doesn't stop an install: this one goes
/// on to fail, and says so by opening the release's page.
#[gpui_kit::test]
fn an_install_goes_on_without_its_window(cx: &mut TestAppContext) {
    let Window {
        cx,
        app,
        _shutdown,
        _folder,
    } = open_in(cx, with_simples_button());
    let source = nowhere(&_folder);
    let gone = app.downgrade();
    app.update(cx, |app, cx| {
        app.install_update(release("9.3.0"), source, cx)
    });
    drop(app);
    // Threads of the app's wake the executor as they end with it.
    cx.executor().allow_parking();
    cx.update(|window, _| window.remove_window());
    assert!(gone.upgrade().is_none(), "the window's app is still held");
    cx.run_until_parked();
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://example.com/release")
    );
}
