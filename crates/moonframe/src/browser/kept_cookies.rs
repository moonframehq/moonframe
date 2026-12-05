//! Sign-ins that last across launches. A site that signs its reader in
//! with a session cookie (no `Expires`, no `Max-Age`) would sign them out
//! at every launch and update, since WebKit keeps those in memory only.
//!
//! So the app keeps them itself, never in WebKit's cookie file: after each
//! change to the store `ui.browser`'s pages share, it reads the session
//! cookies there and saves them where it keeps its secrets ([`vault`]), and
//! at launch it puts them back, as session cookies, before the first page
//! loads. The store is only read while pages run, so a cookie a site
//! removes or replaces is never set again. Each is kept [`record::KEPT`]
//! from when it was first seen, never renewed by the store changing; the
//! `forget-sign-ins` command signs pages out of them and forgets them. One
//! that names a storage partition is left as WebKit holds it. Sealed and
//! folder pages have stores of their own, never kept.

#![allow(
    unsafe_code,
    reason = "WebKit's cookie store and Foundation's cookies; each call says why it is sound"
)]

mod observer;
mod record;
mod vault;

use {
    futures::{
        FutureExt as _,
        future::{LocalBoxFuture, Shared},
    },
    gpui_kit::BackgroundExecutor,
    objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject},
    objc2_web_kit::{WKHTTPCookieStore, WKWebsiteDataStore},
    observer::Observer,
    std::{cell::OnceCell, path::PathBuf, rc::Rc, sync::OnceLock, time::Duration},
    vault::{Vault, Writer},
};

/// The longest a page waits for the kept sign-ins to be back.
const RESTORING: Duration = Duration::from_secs(2);

/// The folder sign-ins are kept in, the app's own for its profile; without
/// one (a run that keeps nothing of the user's), none are kept.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

thread_local! {
    static KEEPER: OnceCell<Keeper> = const { OnceCell::new() };
}

/// Keeps sign-ins in `folder` from now on.
pub(crate) fn keep_in(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

/// The store the pages share.
fn store(main: MainThreadMarker) -> Retained<WKHTTPCookieStore> {
    // SAFETY: the default store and its cookie store, on the main thread.
    unsafe { WKWebsiteDataStore::defaultDataStore(main).httpCookieStore() }
}

struct Keeper {
    /// Done once kept sign-ins are back in the store.
    restored: Shared<LocalBoxFuture<'static, ()>>,
    /// Hearing the store, once they are; the store holds it weakly.
    observer: Rc<OnceCell<Retained<Observer>>>,
}

impl Keeper {
    fn start(executor: &BackgroundExecutor) -> Self {
        let vault = FOLDER.get().cloned().map(Vault::new);
        let observer = Rc::new(OnceCell::new());
        let slot = observer.clone();
        let read = executor.spawn(async move {
            let kept = vault.as_ref().map(Vault::read).unwrap_or_default();
            (vault, kept)
        });
        let timer = executor.timer(RESTORING);
        let restored = async move {
            let (vault, kept) = read.await;
            let (Some(vault), Some(main)) = (vault, MainThreadMarker::new()) else {
                return;
            };
            let store = store(main);
            // Pages wait for it, so never longer than a moment.
            let _ = futures::future::select(observer::restore(&store, &kept), timer).await;
            let observer = Observer::new(main, kept, Writer::new(vault));
            // SAFETY: on the main thread; `slot` keeps the observer as long
            // as this thread, so the store's weak reference never dangles.
            unsafe { store.addObserver(ProtocolObject::from_ref(&*observer)) };
            observer.renew(&store);
            let _ = slot.set(observer);
        };
        Self {
            restored: restored.boxed_local().shared(),
            observer,
        }
    }
}

/// Done once the sign-ins kept from the last launch are back in the store,
/// which a page built before then would load without: wait for it before
/// building one. Starts keeping them the first time.
pub(crate) fn restored(executor: &BackgroundExecutor) -> Shared<LocalBoxFuture<'static, ()>> {
    KEEPER.with(|keeper| {
        keeper
            .get_or_init(|| Keeper::start(executor))
            .restored
            .clone()
    })
}

/// Signs pages out of their session sign-ins and forgets the kept ones.
pub(crate) fn forget(executor: &BackgroundExecutor) -> LocalBoxFuture<'static, ()> {
    let restored = restored(executor);
    let observer = KEEPER.with(|keeper| keeper.get().map(|keeper| keeper.observer.clone()));
    async move {
        restored.await;
        let (Some(observer), Some(main)) = (observer, MainThreadMarker::new()) else {
            return;
        };
        if let Some(observer) = observer.get() {
            observer.forget(&store(main));
        }
    }
    .boxed_local()
}

/// Waits a moment for the last kept sign-ins to be saved, as the app quits.
pub(crate) fn flush() {
    KEEPER.with(|keeper| {
        if let Some(observer) = keeper.get().and_then(|keeper| keeper.observer.get()) {
            observer.flush();
        }
    });
}
