//! `app:web-window`: an address opened in a window of its own that shares
//! the app's browsers' sign-ins (their data store), rather than in the
//! system's browser: an emailed sign-in link signs the app's pages in.
//! `{ open = "https://..." }`, https only.

use crate::{APP, Data, Error};

/// The longest address it opens.
const MAX_URL: usize = 2048;

/// The address `msg` asks to open.
pub(super) fn web_window(msg: &Data) -> Result<String, Error> {
    let usage = || {
        Error::new(format!(
            "`{APP}web-window` takes {{ open = \"https://...\" }}"
        ))
    };
    let Data::Map(fields) = msg else {
        return Err(usage());
    };
    if let Some(key) = fields.keys().find(|key| key.as_str() != "open") {
        return Err(Error::new(format!(
            "`{APP}web-window`: unknown key `{key}`; it takes `open`"
        )));
    }
    let Some(Data::String(url)) = fields.get("open") else {
        return Err(usage());
    };
    let https = url
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"));
    if !https || url.len() > MAX_URL || !crate::is_web_url(url) {
        return Err(Error::new(format!(
            "`{APP}web-window` opens an https address of at most {MAX_URL} bytes"
        )));
    }
    Ok(url.clone())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::collections::BTreeMap};

    fn open(url: &str) -> Data {
        Data::Map(BTreeMap::from([("open".to_owned(), Data::from(url))]))
    }

    #[test]
    fn an_https_address_opens_in_a_web_window() {
        assert_eq!(
            web_window(&open("https://news.example/sign-in?token=1")).unwrap(),
            "https://news.example/sign-in?token=1"
        );
        for refused in [
            open("http://news.example/"),
            open("file:///etc/passwd"),
            open("javascript:alert(1)"),
            open(&format!("https://news.example/{}", "a".repeat(MAX_URL))),
            Data::from("https://news.example/"),
            Data::Map(BTreeMap::from([
                ("open".to_owned(), Data::from("https://news.example/")),
                ("title".to_owned(), Data::from("x")),
            ])),
        ] {
            assert!(web_window(&refused).is_err(), "{refused:?}");
        }
    }
}
