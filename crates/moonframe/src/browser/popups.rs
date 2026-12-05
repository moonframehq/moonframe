//! Sign-in popups a `ui.browser` page opens onto the hosts its element
//! lists (`popups`) or its own, and windows that share the app's browsers'
//! sign-ins (`app:web-window`). A popup is a window of its own, made from
//! the page's configuration (its data store, and the opener the sign-in
//! answers to), only for a `window.open` that gives a size, as sign-in
//! popups do: a link opened in a new tab or window (a middle or modifier
//! click, `target="_blank"`) stays the mod's `open`. It stays hidden and
//! untitled until a document of its own commits, keeps its main frame on
//! those hosts, and closes if its first load ends without one, or as the
//! page closes it. macOS, so far: elsewhere popups are refused as before,
//! and a web window is the system's browser.

use std::sync::{Arc, Mutex};

#[cfg(all(feature = "browser", target_os = "macos"))]
pub(super) mod macos;

/// Opens `url` in a web window that shares the app's browsers' sign-ins
/// (`app:web-window`); where there is none, in the system's browser. It
/// loads once the sign-ins kept from the last launch are back in the store
/// it shares, as a `ui.browser` page does, which also starts keeping them.
pub(crate) fn web_window(url: &str, cx: &mut gpui_kit::App) {
    #[cfg(all(feature = "browser", target_os = "macos"))]
    {
        let restored = super::kept_cookies::restored(cx.background_executor());
        let url = url.to_owned();
        cx.spawn(async move |_| {
            restored.await;
            macos::web_window(&url);
        })
        .detach();
    }
    #[cfg(not(all(feature = "browser", target_os = "macos")))]
    cx.open_url(url);
}

/// Where a page's popups may go, shared with its view's handlers.
#[derive(Clone, Default)]
pub(crate) struct Popups(Arc<Mutex<Allowed>>);

#[derive(Default)]
struct Allowed {
    /// The element's `popups`.
    hosts: Vec<String>,
    /// The page's own host, as it last loaded.
    page: Option<String>,
}

impl Popups {
    pub(super) fn new(hosts: &[String]) -> Self {
        let popups = Self::default();
        popups.set_hosts(hosts);
        popups
    }

    /// Takes the element's `popups`.
    pub(super) fn set_hosts(&self, hosts: &[String]) {
        if let Ok(mut allowed) = self.0.lock()
            && allowed.hosts != hosts
        {
            allowed.hosts = hosts.to_vec();
        }
    }

    /// The page's document at `url` committed: its own host may take
    /// popups too, if it is on the web; a page of no host (a blank or
    /// inline one) has none. Called only once a load commits, so a
    /// navigation that failed before then never names the page's host.
    #[cfg_attr(
        not(all(feature = "browser", any(target_os = "macos", windows))),
        allow(dead_code)
    )]
    pub(super) fn page_at(&self, url: &str) {
        if let Ok(mut allowed) = self.0.lock() {
            allowed.page = host_of(url).filter(|_| on_the_web(url));
        }
    }

    /// Whether the page may open a popup onto `url`: it lists hosts, and
    /// the window was asked for with a `size` (a `window.open` with one).
    #[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
    pub(super) fn opens(&self, url: &str, sized: bool) -> bool {
        sized && self.0.lock().is_ok_and(|allowed| !allowed.hosts.is_empty()) && self.allows(url)
    }

    /// Whether a popup's page may be at `url`: a blank page it goes on
    /// from, or a listed host, the page's own, or a subdomain of either.
    pub(super) fn allows(&self, url: &str) -> bool {
        if url == "about:blank" {
            return true;
        }
        let Some(host) = host_of(url).filter(|_| on_the_web(url)) else {
            return false;
        };
        let Ok(allowed) = self.0.lock() else {
            return false;
        };
        let under = |listed: &String| host == *listed || host.ends_with(&format!(".{listed}"));
        allowed.hosts.iter().any(under) || allowed.page.as_ref().is_some_and(under)
    }
}

/// Whether a popup's frame, or a web window, may go to `url`: a page on
/// the web, or the blank and inline documents pages make (`about:srcdoc`,
/// a `blob:` a script built), as a `ui.browser` page may; never a `file:`
/// one or another app's scheme.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
fn in_a_page(url: &str) -> bool {
    url == "about:blank"
        || url.starts_with("about:srcdoc")
        || url.starts_with("blob:")
        || on_the_web(url)
}

/// Whether `url` is a page on the web, http or https: never a `file:` one,
/// which a web page must not reach.
fn on_the_web(url: &str) -> bool {
    moonframe_core::is_web_url(url)
        && url.split_once("://").is_some_and(|(scheme, _)| {
            matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
        })
}

/// The host `url` names, lowercase: `https://User@Accounts.Example:443/x`'s
/// `accounts.example`. A backslash ends the authority as a slash does, as
/// WebKit reads http and https addresses, so the two never disagree.
fn host_of(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '\\', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = match host.strip_prefix('[') {
        // An IPv6 address, in brackets.
        Some(inner) => inner.split(']').next()?,
        None => host.split(':').next()?,
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_popup_goes_onto_listed_hosts_or_the_pages_own() {
        let popups = Popups::new(&["login.acme.example".to_owned()]);
        popups.page_at("https://news.example/today");
        for url in [
            "https://login.acme.example/authorize?x=1",
            "https://eu.login.acme.example/",
            "https://news.example/sso/callback",
            "https://www.news.example/",
            "about:blank",
        ] {
            assert!(popups.allows(url), "{url}");
            assert!(popups.opens(url, true), "{url}");
        }
        for url in [
            "https://evil.example/",
            "https://login.acme.example.evil.example/",
            "https://notnews.example/",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(!popups.allows(url), "{url}");
        }
        // A link opened in a new tab or window (no size) stays the mod's.
        assert!(!popups.opens("https://login.acme.example/", false));
        // A page that lists none opens none, even onto its own host.
        let none = Popups::new(&[]);
        none.page_at("https://news.example/");
        assert!(!none.opens("https://news.example/x", true));
    }

    #[test]
    fn only_a_page_on_the_web_names_its_own_host() {
        let popups = Popups::new(&["login.example".to_owned()]);
        popups.page_at("https://news.example/");
        assert!(popups.allows("https://news.example/sso"));
        for url in [
            "blob:https://evil.example/5f0c",
            "file://evil.example/x",
            "about:blank",
        ] {
            popups.page_at(url);
            assert!(!popups.allows("https://evil.example/"), "{url}");
            assert!(!popups.allows("https://news.example/sso"), "{url}");
        }
        assert!(popups.allows("https://login.example/"));
    }

    #[test]
    fn frames_take_inline_documents_but_no_files() {
        for url in [
            "about:blank",
            "about:srcdoc",
            "blob:https://accounts.example/5f0c",
            "https://accounts.example/frame",
        ] {
            assert!(in_a_page(url), "{url}");
        }
        for url in [
            "file:///etc/passwd",
            "about:config",
            "mailto:a@b.example",
            "acme://x",
        ] {
            assert!(!in_a_page(url), "{url}");
        }
    }

    #[test]
    fn only_http_and_https_pages_are_on_the_web() {
        for url in ["https://example.com/", "HTTP://example.com"] {
            assert!(on_the_web(url), "{url}");
        }
        for url in [
            "file:///etc/passwd",
            "file://localhost/etc/passwd",
            "about:blank",
            "data:,x",
        ] {
            assert!(!on_the_web(url), "{url}");
        }
    }

    #[test]
    fn a_host_is_read_from_its_address() {
        for (url, host) in [
            ("https://Accounts.Example:443/x", Some("accounts.example")),
            ("https://user:pw@login.example/", Some("login.example")),
            ("http://news.example?x#y", Some("news.example")),
            ("https://[::1]:8080/", Some("::1")),
            ("about:blank", None),
            ("https:///nothing", None),
            (
                r"https://evil.example\@login.acme.example/",
                Some("evil.example"),
            ),
        ] {
            assert_eq!(host_of(url).as_deref(), host, "{url}");
        }
    }
}
