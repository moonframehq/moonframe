//! A web page's content blocking (`ui.browser`'s `block`, `hide` and
//! `blocking`). Its hosts and selectors become WebKit content rules: a load
//! from a listed host (or a subdomain) is refused, and the selectors are
//! hidden. The host's script ([`SCRIPT`]) makes a refused load look like an
//! empty success to the page, so an ad-blocker wall has nothing to see. A
//! page whose rules apply as it is built waits for them before its first
//! load; a change to the lists or to `blocking` swaps them and reloads.
//! Lists WebKit will not take leave the page unblocked (it fails open).
//! macOS, so far: elsewhere a page loads as if it had none.

use {
    super::{BLANK, Page},
    moonframe_core::{Blocking, Browser},
    std::{cell::RefCell, rc::Rc, sync::Arc},
};

/// The host's script for refused loads; `/*HOSTS*/` takes the hosts.
const SCRIPT: &str = include_str!("blocking.js");

/// The most selectors one hiding rule joins.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
const SELECTORS_PER_RULE: usize = 64;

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
    /// The key of the lists attached to the view now.
    applied: Option<String>,
    /// The keys of the host lists the view has the script for.
    scripted: Vec<String>,
    /// Rules are being put in place; `again` once more after that.
    settling: bool,
    again: bool,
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
        if cfg!(target_os = "macos") && inner.on && inner.lists.is_some() {
            inner.held = Some(url);
            BLANK.to_owned()
        } else {
            url
        }
    }

    /// The host's script the view is built with, for the hosts it refuses.
    pub(super) fn first_script(&self) -> Option<String> {
        let mut inner = self.0.borrow_mut();
        let lists = inner.lists.clone()?;
        if !cfg!(target_os = "macos") || lists.hosts.is_empty() {
            return None;
        }
        inner.scripted.push(hosts_key(&lists));
        Some(script(&lists.hosts))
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

/// The name WebKit keeps `lists`' rules under.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
fn identifier(lists: &Blocking) -> String {
    format!("moonframe-blocking-{}", lists.key())
}

/// A key for `lists`' hosts alone, which the script is for.
fn hosts_key(lists: &Blocking) -> String {
    Blocking {
        hosts: lists.hosts.clone(),
        hide: Vec::new(),
    }
    .key()
}

/// The host's script for refused loads from `hosts`.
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
        let filter = format!(
            "^[a-z][a-z0-9.+-]*://([^/?#]+\\.)?{}[:/?#]",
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
#[allow(
    unsafe_code,
    reason = "WebKit's rule store and content controller; see SAFETY"
)]
mod macos {
    use {
        super::{Page, hosts_key, identifier, rules, script},
        block2::RcBlock,
        objc2::{MainThreadMarker, MainThreadOnly as _, Message as _, rc::Retained},
        objc2_foundation::{NSError, NSString},
        objc2_web_kit::{
            WKContentRuleList, WKContentRuleListStore, WKUserContentController, WKUserScript,
            WKUserScriptInjectionTime,
        },
        std::{cell::RefCell, collections::HashMap, rc::Rc},
    };

    thread_local! {
        /// The rules compiled or found this run, by identifier.
        static RULES: RefCell<HashMap<String, Retained<WKContentRuleList>>> =
            RefCell::new(HashMap::new());
    }

    pub(super) fn settle(page: &Rc<Page>) {
        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        if page.native.borrow().is_none() {
            // Settled once it is built.
            return;
        }
        let wanted = {
            let mut inner = page.blocking.0.borrow_mut();
            if inner.settling {
                inner.again = true;
                return;
            }
            let wanted = inner.lists.clone().filter(|_| inner.on);
            let key = wanted.as_deref().map(identifier);
            if key == inner.applied && inner.held.is_none() {
                return;
            }
            inner.settling = true;
            wanted
        };
        let page = page.clone();
        match wanted {
            None => finish(&page, None, main),
            Some(lists) => {
                let id = identifier(&lists);
                with_rules(id.clone(), rules(&lists), main, move |found| match found {
                    Ok(list) => finish(&page, Some((id, list)), main),
                    Err(error) => {
                        tracing::warn!("browser {}: {error}; it loads unblocked", page.outbox.key);
                        finish(&page, None, main);
                    },
                });
            },
        }
    }

    /// Attaches `list` (or none) to `page`'s view in place of what was,
    /// gives it the script for its hosts, and goes on.
    fn finish(
        page: &Rc<Page>,
        list: Option<(String, Retained<WKContentRuleList>)>,
        main: MainThreadMarker,
    ) {
        let held = {
            let mut inner = page.blocking.0.borrow_mut();
            let controller = page.native.borrow().as_ref().map(|native| {
                // SAFETY: the view's own content controller, on the main thread.
                unsafe { native.web_view().configuration().userContentController() }
            });
            let changed = inner.applied != list.as_ref().map(|(id, _)| id.clone());
            if let Some(controller) = &controller {
                if changed {
                    if let Some(old) = inner.applied.as_ref().and_then(|id| cached(id)) {
                        // SAFETY: a list this controller was given.
                        unsafe { controller.removeContentRuleList(&old) };
                    }
                    if let Some((_, list)) = &list {
                        // SAFETY: a compiled list, on the main thread.
                        unsafe { controller.addContentRuleList(list) };
                    }
                }
                if let Some(lists) = inner.lists.clone().filter(|lists| !lists.hosts.is_empty()) {
                    let key = hosts_key(&lists);
                    if !inner.scripted.contains(&key) {
                        add_script(controller, &script(&lists.hosts), main);
                        inner.scripted.push(key);
                    }
                }
            }
            inner.applied = list.map(|(id, _)| id);
            inner.settling = false;
            let again = std::mem::take(&mut inner.again);
            (inner.held.take(), changed, again)
        };
        match held {
            (Some(url), ..) => {
                let mut state = page.state.borrow_mut();
                page.go(&mut state, &url);
            },
            (None, true, _) => {
                if let Some(view) = &*page.native.borrow() {
                    view.reload();
                }
            },
            (None, false, _) => {},
        }
        if held.2 {
            settle(page);
        }
    }

    fn add_script(controller: &WKUserContentController, source: &str, main: MainThreadMarker) {
        // SAFETY: a script of the host's own, run in every frame as it
        // starts, on the main thread.
        unsafe {
            let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(main),
                &NSString::from_str(source),
                WKUserScriptInjectionTime::AtDocumentStart,
                false,
            );
            controller.addUserScript(&script);
        }
    }

    fn cached(id: &str) -> Option<Retained<WKContentRuleList>> {
        RULES.with_borrow(|rules| rules.get(id).cloned())
    }

    /// Runs `then` with the rules named `id`: compiled this run, kept by
    /// WebKit from an earlier one, or compiled now from `json`.
    fn with_rules(
        id: String,
        json: String,
        main: MainThreadMarker,
        then: impl FnOnce(Result<Retained<WKContentRuleList>, String>) + 'static,
    ) {
        if let Some(list) = cached(&id) {
            return then(Ok(list));
        }
        // SAFETY: the main thread's default store.
        let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(main) }) else {
            return then(Err("WebKit has no content rule store".to_owned()));
        };
        let then = Rc::new(RefCell::new(Some(then)));
        let keep = {
            let id = id.clone();
            move |list: Retained<WKContentRuleList>| {
                RULES.with_borrow_mut(|rules| rules.insert(id.clone(), list.clone()));
                list
            }
        };
        let compile = {
            let (store, id, then, keep) = (store.retain(), id.clone(), then.clone(), keep.clone());
            move || {
                let (then, keep) = (then.clone(), keep.clone());
                let compiled =
                    RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
                        let Some(then) = then.borrow_mut().take() else {
                            return;
                        };
                        // SAFETY: WebKit passes a valid list or error, or null.
                        match unsafe { list.as_ref() } {
                            Some(list) => then(Ok(keep(list.retain()))),
                            None => then(Err(format!(
                                "WebKit would not take the blocking rules: {}",
                                // SAFETY: as above.
                                unsafe { error.as_ref() }.map_or_else(
                                    || "unknown".to_owned(),
                                    |error| error.localizedDescription().to_string()
                                )
                            ))),
                        }
                    });
                // SAFETY: plain strings, and a block WebKit calls once on
                // the main thread.
                unsafe {
                    store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                        Some(&NSString::from_str(&id)),
                        Some(&NSString::from_str(&json)),
                        Some(&compiled),
                    );
                }
            }
        };
        let found = RcBlock::new(move |list: *mut WKContentRuleList, _: *mut NSError| {
            // SAFETY: WebKit passes a valid list, or null when it has none.
            match unsafe { list.as_ref() } {
                Some(list) => {
                    if let Some(then) = then.borrow_mut().take() {
                        then(Ok(keep(list.retain())));
                    }
                },
                None => compile(),
            }
        });
        // SAFETY: a plain string, and a block WebKit calls once on the main
        // thread.
        unsafe {
            store.lookUpContentRuleListForIdentifier_completionHandler(
                Some(&NSString::from_str(&id)),
                Some(&found),
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
