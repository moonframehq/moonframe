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
    std::os::unix::fs::symlink(
        apps.join("apps/simple/components/update-button.luau"),
        components.join("update-button.luau"),
    )
    .unwrap();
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
