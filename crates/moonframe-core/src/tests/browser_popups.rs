use super::*;

fn browser(keys: &str) -> Result<crate::Browser, String> {
    let source = format!(
        r#"return mod {{ view = function()
          return ui.browser {{ id = "reader", url = "https://news.example/", {keys} }} end }}"#
    );
    match view_of(&source)? {
        Node::Browser(browser) => Ok(browser),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_browser_names_the_hosts_its_popups_may_open_onto() {
    let read =
        browser(r#"popups = { "Login.Acme.example", "accounts.example", "login.acme.example" }"#)
            .unwrap();
    // Lowercase, each once, in the order given.
    assert_eq!(read.popups, ["login.acme.example", "accounts.example"]);
    assert!(browser("").unwrap().popups.is_empty());
    for (keys, said) in [
        (r#"popups = { "https://login.example" }"#, "not a host name"),
        (r#"popups = { "login..example" }"#, "not a host name"),
        (r#"popups = "login.example""#, ""),
    ] {
        let error = browser(keys).unwrap_err();
        assert!(error.contains(said), "{keys}: {error}");
    }
    let many: Vec<String> = (0..65).map(|n| format!("\"h{n}.example\"")).collect();
    let error = browser(&format!("popups = {{ {} }}", many.join(", "))).unwrap_err();
    assert!(error.contains("more than 64 hosts"), "{error}");
    // A folder app opens none. An absolute folder: Windows wants a drive.
    let folder = if cfg!(windows) {
        "C:/tmp/acme"
    } else {
        "/tmp/acme"
    };
    let source = format!(
        r#"return mod {{ view = function()
          return ui.browser {{ id = "app", folder = "{folder}", popups = {{ "login.example" }} }} end }}"#
    );
    let error = view_of(&source).unwrap_err();
    assert!(error.contains("for web pages, not a folder app"), "{error}");
}
