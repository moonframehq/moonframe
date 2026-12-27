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
