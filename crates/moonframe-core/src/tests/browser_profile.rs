use super::*;

fn browser(keys: &str) -> Result<crate::Browser, String> {
    let source = format!(
        r#"return mod {{ view = function() return ui.browser {{ id = "a", {keys} }} end }}"#
    );
    match view_of(&source)? {
        Node::Browser(browser) => Ok(browser),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_web_page_may_have_a_profile_of_its_own() {
    let read = browser(r#"url = "https://acme.example/", profile = "agent""#).unwrap();
    assert_eq!(read.profile.as_deref(), Some("agent"));
    assert_eq!(browser("").unwrap().profile, None);
    assert!(browser(r#"profile = "../mine""#).is_err());
    let folder = if cfg!(windows) {
        "C:/tmp/acme"
    } else {
        "/tmp/acme"
    };
    let error = browser(&format!(r#"folder = "{folder}", profile = "agent""#)).unwrap_err();
    assert!(error.contains("`profile` is for web pages"), "{error}");
}
