//! The pill offering an update: shown over the app, gone at Later, and back
//! only for a newer release.

use super::*;

const SHELL: &str = r#"
return mod {
    view = function(state) return shell(state, ui.text "app") end,
}"#;

fn offer(window: &mut Window<'_>, version: &str) {
    let release = crate::update::Release {
        version: version.to_owned(),
        page: "https://example.com/release".to_owned(),
        asset: None,
        sums: None,
    };
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.offer_update(release, cx));
    window.settle();
}

#[gpui_kit::test]
fn later_hides_an_update_until_a_newer_one(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    assert!(!window.shows("update-pill"));

    offer(&mut window, "1.2.0");
    assert!(window.shows("update-pill"));

    window.click("update-later");
    assert!(!window.shows("update-pill"));

    // The next hour's check finds the same release.
    offer(&mut window, "1.2.0");
    assert!(!window.shows("update-pill"));

    offer(&mut window, "1.3.0");
    assert!(window.shows("update-pill"));
}
