//! A web page's content blocking (`ui.browser`'s `block`, `hide` and
//! `blocking`). Its hosts and selectors become WebKit content rules: a
//! third-party load from a listed host (or a subdomain) is refused, so a
//! listed site's own pages and what they load from it still load, and each
//! selector is hidden by a rule of its own, so one WebKit cannot read costs
//! only itself. The host's script ([`SCRIPT`]) makes a refused load (from a
//! listed host, a third party to the page) look like an
//! empty success to the page, so a simple ad-blocker wall (one waiting for
//! its bait to fail) lets the reader through. That is no stealth: a page
//! that looks harder (at `fetch` itself, or at which hosts answer empty)
//! can still tell blocking is on and which hosts are listed. The script is
//! in the page only while the rules that refuse those hosts are. A page
//! whose rules apply as it is built waits for them before its first load,
//! and any address it is sent to meanwhile waits with it; a change to the
//! lists or to `blocking` swaps them and reloads. Rules WebKit will not
//! compile at all cost the hiding alone: the hosts are still refused.
//! macOS, so far: elsewhere a page loads as if it had none.

use {
    super::{BLANK, Page},
    moonframe_core::{Blocking, Browser},
    sha2::{Digest as _, Sha256},
    std::{cell::RefCell, fmt::Write as _, rc::Rc, sync::Arc},
};

/// The host's script for refused loads; `/*HOSTS*/` takes the hosts.
const SCRIPT: &str = include_str!("blocking.js");

/// The start of every name WebKit keeps these rules under.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
const PREFIX: &str = "moonframe-blocking-";

/// Where a page's blocking stands.
#[derive(Default)]
pub(super) struct Blocker(RefCell<Inner>);

#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
#[derive(Default)]
struct Inner {
    /// The lists the element names, and whether they apply.
    lists: Option<Arc<Blocking>>,
    on: bool,
    /// The address the page goes to once its rules are in place.
    held: Option<String>,
    /// The identifier of the rules attached to the view now.
    applied: Option<String>,
    /// Rules are being put in place; `again` once more after that.
    settling: bool,
    again: bool,
    /// What applies changed while more changes waited: reload once they
    /// are in place.
    stale: bool,
    /// When rules were last compiled for the page (see `macos::GAP`).
    compiled: Option<std::time::Instant>,
    /// The rules and script the view has now.
    #[cfg(all(feature = "browser", target_os = "macos"))]
    attached: macos::Attached,
}

impl Blocker {
    pub(super) fn new(element: &Browser) -> Self {
        Self(RefCell::new(Inner {
            lists: element.block.clone(),
            on: element.blocking,
            ..Inner::default()
        }))
    }

    /// What the view is first built to show: `url`, or a blank page while
    /// the rules it waits for are put in place (then `url`).
    pub(super) fn first(&self, url: String) -> String {
        let mut inner = self.0.borrow_mut();
        if cfg!(all(feature = "browser", target_os = "macos")) && inner.on && inner.lists.is_some()
        {
            inner.held = Some(url);
            BLANK.to_owned()
        } else {
            url
        }
    }

    /// Whether the page waits for its rules, first ones or new ones being
    /// put in place: then `url` is where it goes once they are, in place
    /// of any address held before, so no load runs ahead of them.
    pub(super) fn hold(&self, url: &str) -> bool {
        let mut inner = self.0.borrow_mut();
        if let Some(held) = &mut inner.held {
            url.clone_into(held);
            true
        } else if inner.settling {
            inner.held = Some(url.to_owned());
            true
        } else {
            false
        }
    }

    /// Takes what the element asks: whether what applies changed.
    pub(super) fn update(&self, element: &Browser) -> bool {
        let mut inner = self.0.borrow_mut();
        if inner.on == element.blocking && inner.lists == element.block {
            return false;
        }
        inner.lists.clone_from(&element.block);
        inner.on = element.blocking;
        true
    }
}

/// Puts `page`'s rules in place as its element asks, then goes to the
/// address held for them, or reloads the page when what applies changed.
/// Called once its view is built and whenever the element's lists change.
pub(super) fn settle(page: &Rc<Page>) {
    #[cfg(all(feature = "browser", target_os = "macos"))]
    macos::settle(page);
    #[cfg(not(all(feature = "browser", target_os = "macos")))]
    let _ = page;
}

/// The name WebKit keeps `rules` (as [`rules`] writes them) under: a
/// SHA-256 of them, so different rules never share one, and a change to
/// how lists become rules gives them new names in place of rules saved
/// by an earlier version.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
fn identifier(rules: &str) -> String {
    let mut name = PREFIX.to_owned();
    for byte in Sha256::digest(rules.as_bytes()) {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

/// The host's script for refused loads from `hosts`.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
fn script(hosts: &[String]) -> String {
    let hosts = serde_json::to_string(hosts).unwrap_or_else(|_| "[]".to_owned());
    SCRIPT.replace("/*HOSTS*/ []", &hosts)
}

/// `lists` as WebKit's content rules: each host refused with its
/// subdomains where it is a third party to the page, then each selector
/// hidden by a rule of its own, on every site or on theirs. Joined into
/// one rule, a selector WebKit cannot read fails the whole list; alone, it
/// is passed over and the rest still hide.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
fn rules(lists: &Blocking) -> String {
    let mut rules = Vec::new();
    for host in &lists.hosts {
        // After any user name and password (WebKit matches the address as
        // serialized, with one `@` at most), the host or a subdomain of it:
        // labels without `@` or `:`, then the root's dot (the same host) and
        // a port, if any, so the user part cannot pass for one.
        let filter = format!(
            "^[a-z][a-z0-9.+-]*://([^/?#@]*@)?([^/?#@:]+\\.)?{}\\.?(:[0-9]+)?[/?#]",
            host.replace('.', "\\.")
        );
        // A third party only, as other blockers do: a top-level page is
        // never one, and a site that serves its own pages or assets from a
        // listed host still works there.
        rules.push(serde_json::json!({
            "trigger": { "url-filter": filter, "load-type": ["third-party"] },
            "action": { "type": "block" },
        }));
    }
    for (site, selectors) in &lists.hide {
        let mut trigger = serde_json::json!({ "url-filter": ".*" });
        if let Some(site) = site {
            trigger["if-domain"] = serde_json::json!([format!("*{site}")]);
        }
        for selector in selectors {
            rules.push(serde_json::json!({
                "trigger": trigger,
                "action": { "type": "css-display-none", "selector": selector },
            }));
        }
    }
    serde_json::Value::Array(rules).to_string()
}

#[cfg(all(feature = "browser", target_os = "macos"))]
mod macos;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
