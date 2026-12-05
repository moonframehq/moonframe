//! WebKit's side of a page's blocking: compiling (or finding) its rules in
//! the app's rule store, attaching them and the host's script to the view,
//! and keeping the store to the rules in use and a few for later launches.

#![allow(
    unsafe_code,
    reason = "WebKit's rule store and content controller; see SAFETY"
)]

use {
    super::{PREFIX, Page, identifier, rules, script},
    block2::RcBlock,
    dispatch2::{DispatchQueue, DispatchTime, MainThreadBound},
    moonframe_core::Blocking,
    objc2::{MainThreadMarker, MainThreadOnly as _, Message as _, rc::Retained},
    objc2_foundation::{NSArray, NSError, NSString},
    objc2_web_kit::{
        WKContentRuleList, WKContentRuleListStore, WKUserContentController, WKUserScript,
        WKUserScriptInjectionTime,
    },
    std::{
        cell::RefCell,
        collections::{HashMap, HashSet},
        rc::Rc,
        sync::Arc,
        time::{Duration, Instant},
    },
};

/// The least time between two compiles of a page's rules.
const GAP: Duration = Duration::from_secs(1);

/// How many rule lists the store keeps for later launches beyond those in
/// use: past that, compiling another forgets the unused ones.
const KEPT: usize = 16;

thread_local! {
    /// The rules attached to a view now, by identifier, with how many
    /// views have them.
    static RULES: RefCell<HashMap<String, Kept>> = RefCell::new(HashMap::new());
}

struct Kept {
    list: Retained<WKContentRuleList>,
    users: usize,
}

/// The rules and the script a page's view was given.
#[derive(Default)]
pub(super) struct Attached {
    list: Option<(String, Retained<WKContentRuleList>)>,
    script: Option<Retained<WKUserScript>>,
}

impl Attached {
    /// Gives `controller` `rules` (or none) and their hosts' script in
    /// place of what it had.
    fn swap(
        &mut self,
        controller: &WKUserContentController,
        rules: Option<&Rules>,
        main: MainThreadMarker,
    ) {
        if let Some((id, old)) = self.list.take() {
            // SAFETY: a list this controller was given, on the main thread.
            unsafe { controller.removeContentRuleList(&old) };
            release(&id);
        }
        if let Some(old) = self.script.take() {
            remove_script(controller, &old);
        }
        let Some(rules) = rules else {
            return;
        };
        // SAFETY: a compiled list, on the main thread.
        unsafe { controller.addContentRuleList(&rules.list) };
        RULES.with_borrow_mut(|kept| {
            kept.entry(rules.id.clone())
                .or_insert_with(|| Kept {
                    list: rules.list.clone(),
                    users: 0,
                })
                .users += 1;
        });
        self.list = Some((rules.id.clone(), rules.list.clone()));
        if !rules.lists.hosts.is_empty() {
            self.script = Some(add_script(controller, &script(&rules.lists.hosts), main));
        }
    }
}

impl Drop for Attached {
    fn drop(&mut self) {
        if let Some((id, _)) = &self.list {
            release(id);
        }
    }
}

/// One fewer view has the rules named `id`: none, and they are let go.
fn release(id: &str) {
    // The page may go as the thread ends, after the map.
    let _ = RULES.try_with(|kept| {
        let mut kept = kept.borrow_mut();
        if let Some(rules) = kept.get_mut(id) {
            rules.users = rules.users.saturating_sub(1);
            if rules.users == 0 {
                kept.remove(id);
            }
        }
    });
}

/// Rules ready for a view, and the lists they are for.
struct Rules {
    id: String,
    lists: Arc<Blocking>,
    list: Retained<WKContentRuleList>,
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
        let json = wanted.as_deref().map(rules);
        let id = json.as_deref().map(identifier);
        if id == inner.applied && inner.held.is_none() && !inner.stale {
            return;
        }
        inner.settling = true;
        // Rules not in use yet are compiled (or read from disk), which is
        // costly: at most once per GAP, so lists a mod changes on every
        // frame cost a compile a second, of the latest lists.
        if let Some(id) = &id
            && !RULES.with_borrow(|kept| kept.contains_key(id))
        {
            let since = inner.compiled.map(|at| at.elapsed());
            if let Some(since) = since.filter(|since| *since < GAP) {
                drop(inner);
                later(page, GAP - since, main);
                return;
            }
            inner.compiled = Some(Instant::now());
        }
        wanted.zip(json.zip(id))
    };
    let page = page.clone();
    match wanted {
        None => finish(&page, None, main),
        Some((lists, (json, id))) => {
            with_rules(id.clone(), json, main, move |found| match found {
                Ok(list) => finish(&page, Some(Rules { id, lists, list }), main),
                Err(error) if !lists.hide.is_empty() && !lists.hosts.is_empty() => {
                    tracing::warn!(
                        "browser {}: {error}; it blocks its hosts but hides nothing",
                        page.outbox.key
                    );
                    hosts_only(page, lists, main);
                },
                Err(error) => {
                    tracing::warn!("browser {}: {error}; it loads unblocked", page.outbox.key);
                    finish(&page, None, main);
                },
            });
        },
    }
}

/// Puts `lists`' hosts alone in place, once WebKit would not take their
/// selectors (it takes a whole list or none of it, and a selector it
/// cannot read passes the element's checks): a bad selector costs the
/// hiding, never the refused hosts.
fn hosts_only(page: Rc<Page>, lists: Arc<Blocking>, main: MainThreadMarker) {
    let json = rules(&Blocking {
        hosts: lists.hosts.clone(),
        hide: Vec::new(),
    });
    let id = identifier(&json);
    with_rules(id.clone(), json, main, move |found| match found {
        Ok(list) => finish(&page, Some(Rules { id, lists, list }), main),
        Err(error) => {
            tracing::warn!("browser {}: {error}; it loads unblocked", page.outbox.key);
            finish(&page, None, main);
        },
    });
}

/// Settles `page` again after `wait`, with whatever its element asks
/// then. It stays settling meanwhile, so navigation waits (see
/// `Blocker::hold`) and changes only mark it to look again.
fn later(page: &Rc<Page>, wait: Duration, main: MainThreadMarker) {
    let page = MainThreadBound::new(Rc::downgrade(page), main);
    let when = DispatchTime::try_from(wait).unwrap_or(DispatchTime::NOW);
    let _ = DispatchQueue::main().after(when, move || {
        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        let Some(page) = page.into_inner(main).upgrade() else {
            return;
        };
        {
            let mut inner = page.blocking.0.borrow_mut();
            inner.settling = false;
            inner.again = false;
        }
        settle(&page);
    });
}

/// What a page does once its rules are in place.
enum Next {
    /// The lists changed meanwhile: put those in place first.
    Again,
    Go(String),
    Reload,
    Stay,
}

/// Attaches `rules` (or none) to `page`'s view in place of what was, and
/// goes on: to the held address, or reloading when what applies changed,
/// but only once no further change waits, so no load escapes the rules
/// the element asks for now.
fn finish(page: &Rc<Page>, rules: Option<Rules>, main: MainThreadMarker) {
    let next = {
        let mut inner = page.blocking.0.borrow_mut();
        let inner = &mut *inner;
        let id = rules.as_ref().map(|rules| rules.id.clone());
        let mut changed = false;
        if inner.applied != id
            && let Some(native) = &*page.native.borrow()
        {
            // SAFETY: the view's own content controller, on the main thread.
            let controller = unsafe { native.web_view().configuration().userContentController() };
            inner.attached.swap(&controller, rules.as_ref(), main);
            inner.applied = id;
            changed = true;
        }
        inner.settling = false;
        inner.stale |= changed;
        if std::mem::take(&mut inner.again) {
            Next::Again
        } else if let Some(url) = inner.held.take() {
            inner.stale = false;
            Next::Go(url)
        } else if std::mem::take(&mut inner.stale) {
            Next::Reload
        } else {
            Next::Stay
        }
    };
    match next {
        Next::Again => settle(page),
        Next::Go(url) => {
            let mut state = page.state.borrow_mut();
            page.go(&mut state, &url);
        },
        Next::Reload => {
            if let Some(view) = &*page.native.borrow() {
                view.reload();
            }
        },
        Next::Stay => {},
    }
}

fn add_script(
    controller: &WKUserContentController,
    source: &str,
    main: MainThreadMarker,
) -> Retained<WKUserScript> {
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
        script
    }
}

/// Takes `ours` out of `controller`'s scripts. WebKit removes only all of
/// them, so the others (wry's own among them) go back in their order.
fn remove_script(controller: &WKUserContentController, ours: &WKUserScript) {
    // SAFETY: the controller's own scripts, on the main thread.
    unsafe {
        let scripts = controller.userScripts();
        controller.removeAllUserScripts();
        for script in scripts.iter() {
            if !std::ptr::eq(&*script, ours) {
                controller.addUserScript(&script);
            }
        }
    }
}

/// Runs `then` with the rules named `id`: attached to a view now, kept by
/// WebKit from before, or compiled now from `json`.
fn with_rules(
    id: String,
    json: String,
    main: MainThreadMarker,
    then: impl FnOnce(Result<Retained<WKContentRuleList>, String>) + 'static,
) {
    if let Some(list) = RULES.with_borrow(|kept| kept.get(&id).map(|rules| rules.list.clone())) {
        return then(Ok(list));
    }
    // SAFETY: the main thread's default store.
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(main) }) else {
        return then(Err("WebKit has no content rule store".to_owned()));
    };
    let then = Rc::new(RefCell::new(Some(then)));
    let compile = {
        let (store, id, then) = (store.retain(), id.clone(), then.clone());
        move || {
            let (then, swept) = (then.clone(), store.clone());
            let compiled =
                RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
                    let Some(then) = then.borrow_mut().take() else {
                        return;
                    };
                    // SAFETY: WebKit passes a valid list or error, or null.
                    match unsafe { list.as_ref() } {
                        Some(list) => {
                            then(Ok(list.retain()));
                            sweep(&swept);
                        },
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
            // SAFETY: plain strings, and a block WebKit calls once on the
            // main thread.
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
                    then(Ok(list.retain()));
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

/// Once the store keeps more than [`KEPT`] of these rule lists, forgets
/// those no view has, so lists a mod changes again and again do not pile
/// up on disk.
fn sweep(store: &WKContentRuleListStore) {
    let kept = store.retain();
    let listed = RcBlock::new(move |ids: *mut NSArray<NSString>| {
        // SAFETY: WebKit passes the identifiers, or null.
        let Some(ids) = (unsafe { ids.as_ref() }) else {
            return;
        };
        let ours: Vec<String> = ids
            .iter()
            .map(|id| id.to_string())
            .filter(|id| id.starts_with(PREFIX))
            .collect();
        if ours.len() <= KEPT {
            return;
        }
        let used: HashSet<String> = RULES.with_borrow(|rules| rules.keys().cloned().collect());
        let done = RcBlock::new(|_: *mut NSError| {});
        for id in ours.iter().filter(|id| !used.contains(*id)) {
            // SAFETY: a plain string, and a block WebKit calls on the main
            // thread.
            unsafe {
                kept.removeContentRuleListForIdentifier_completionHandler(
                    Some(&NSString::from_str(id)),
                    Some(&done),
                );
            }
        }
    });
    // SAFETY: a block WebKit calls once on the main thread.
    unsafe { store.getAvailableContentRuleListIdentifiers(Some(&listed)) };
}
