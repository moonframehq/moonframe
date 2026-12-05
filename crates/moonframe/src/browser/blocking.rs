//! A web page's content blocking (`ui.browser`'s `block`, `hide` and
//! `blocking`). Its hosts and selectors become WebKit content rules: a load
//! from a listed host (or a subdomain) is refused, and the selectors are
//! hidden. The host's script ([`SCRIPT`]) makes a refused load look like an
//! empty success to the page, so an ad-blocker wall has nothing to see; it
//! is in the page only while the rules that refuse those hosts are. A page
//! whose rules apply as it is built waits for them before its first load,
//! and any address it is sent to meanwhile waits with it; a change to the
//! lists or to `blocking` swaps them and reloads. Lists WebKit will not
//! take leave the page unblocked (it fails open). macOS, so far: elsewhere
//! a page loads as if it had none.

use {
    super::{BLANK, Page},
    moonframe_core::{Blocking, Browser},
    sha2::{Digest as _, Sha256},
    std::{cell::RefCell, fmt::Write as _, rc::Rc, sync::Arc},
};

/// The host's script for refused loads; `/*HOSTS*/` takes the hosts.
const SCRIPT: &str = include_str!("blocking.js");

/// The most selectors one hiding rule joins.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
const SELECTORS_PER_RULE: usize = 64;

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

    /// Whether the page waits for its rules: then `url` is where it goes
    /// once they are in place, in place of the address held before.
    pub(super) fn hold(&self, url: &str) -> bool {
        let mut inner = self.0.borrow_mut();
        match &mut inner.held {
            Some(held) => {
                url.clone_into(held);
                true
            },
            None => false,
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

/// The name WebKit keeps `lists`' rules under: a SHA-256 of them, each
/// list and item with its length, so different lists never share one.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
fn identifier(lists: &Blocking) -> String {
    let mut hash = Sha256::new();
    let mut count = |count: usize| hash.update((count as u64).to_le_bytes());
    count(lists.hosts.len());
    count(lists.hide.len());
    let mut eat = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    for host in &lists.hosts {
        eat(host.as_bytes());
    }
    for (site, selectors) in &lists.hide {
        // Every site, `*`, is no host name.
        eat(site.as_deref().unwrap_or("*").as_bytes());
        eat(&(selectors.len() as u64).to_le_bytes());
        for selector in selectors {
            eat(selector.as_bytes());
        }
    }
    let mut name = PREFIX.to_owned();
    for byte in hash.finalize() {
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
/// subdomains, then the selectors hidden, on every site or on theirs.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
fn rules(lists: &Blocking) -> String {
    let mut rules = Vec::new();
    for host in &lists.hosts {
        // After any user name and password (WebKit matches the address as
        // serialized, with one `@` at most), the host or a subdomain of it:
        // labels without `@` or `:`, then at most a port, so the user part
        // cannot pass for one.
        let filter = format!(
            "^[a-z][a-z0-9.+-]*://([^/?#@]*@)?([^/?#@:]+\\.)?{}(:[0-9]+)?[/?#]",
            host.replace('.', "\\.")
        );
        rules.push(serde_json::json!({
            "trigger": { "url-filter": filter },
            "action": { "type": "block" },
        }));
    }
    for (site, selectors) in &lists.hide {
        for chunk in selectors.chunks(SELECTORS_PER_RULE) {
            let mut trigger = serde_json::json!({ "url-filter": ".*" });
            if let Some(site) = site {
                trigger["if-domain"] = serde_json::json!([format!("*{site}")]);
            }
            rules.push(serde_json::json!({
                "trigger": trigger,
                "action": { "type": "css-display-none", "selector": chunk.join(", ") },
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
