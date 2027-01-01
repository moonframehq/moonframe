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

// keep-sorted start
mod observer;
mod record;
mod vault;
mod writer;
// keep-sorted end

use {
    crate::question::Question,
    futures::{
        FutureExt as _,
        future::{Either, LocalBoxFuture, OptionFuture, Shared, select},
    },
    gpui_kit::{App, BackgroundExecutor, Window},
    objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject},
    objc2_web_kit::{WKHTTPCookieStore, WKWebsiteDataStore},
    observer::Observer,
    std::{
        cell::OnceCell,
        path::PathBuf,
        rc::Rc,
        sync::{
            OnceLock,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    },
    vault::Vault,
    writer::Writer,
};

/// The longest a page waits for the kept sign-ins to be read and back: past
/// it, this run neither restores nor saves them, and the saved ones stay for
/// the next launch.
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
    /// Done once kept sign-ins are back in the store, or the wait is over.
    restored: Shared<LocalBoxFuture<'static, ()>>,
    /// Hearing the store, once they are; the store holds it weakly.
    observer: Rc<OnceCell<Retained<Observer>>>,
    /// The one thread saving them, the observer's too, which quitting
    /// waits for: none without a folder for them.
    writer: Option<Writer>,
}

impl Keeper {
    fn start(executor: &BackgroundExecutor) -> Self {
        let vault = FOLDER.get().cloned().map(Vault::new);
        let observer = Rc::new(OnceCell::new());
        let slot = observer.clone();
        let reading = vault.clone();
        let read = executor.spawn(async move { reading.as_ref().map(Vault::read) });
        // Reading and restoring, together: dropped unfinished when the wait
        // is over, so a late read never restores once pages load.
        let back = async move {
            let saved = read.await?;
            let main = MainThreadMarker::new()?;
            let store = store(main);
            let _ = observer::restore(&store, &saved.kept).await;
            Some((main, store, saved))
        };
        let timer = executor.timer(RESTORING);
        let writer = vault.map(Writer::new);
        let saving = writer.clone();
        let restored = async move {
            match select(back.boxed_local(), timer).await {
                Either::Left((Some((main, store, saved)), _)) => {
                    let Some(writer) = saving else {
                        return;
                    };
                    writer.restored(saved);
                    let observer = Observer::new(main, writer);
                    // SAFETY: on the main thread; `slot` keeps the observer
                    // as long as this thread, so the store's weak reference
                    // never dangles.
                    unsafe { store.addObserver(ProtocolObject::from_ref(&*observer)) };
                    observer.renew(&store);
                    let _ = slot.set(observer);
                },
                // None kept: no folder for them.
                Either::Left((None, _)) => {},
                Either::Right(_) => {
                    tracing::warn!(
                        "browser: kept sign-ins were not back in time; this run keeps none"
                    );
                },
            }
        };
        Self {
            restored: restored.boxed_local().shared(),
            observer,
            writer,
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

/// A read of the store waited its turn: reads it now (on the main thread,
/// where the dispatch queue calls it).
fn time_to_read() {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    KEEPER.with(|keeper| {
        if let Some(observer) = keeper.get().and_then(|keeper| keeper.observer.get()) {
            observer.wait_over(&store(main));
        }
    });
}

/// How long quitting waits for the store's last change to be read.
const SETTLING: Duration = Duration::from_secs(1);

/// Done once the store's last change is read and with the writer (a second
/// at most): quitting waits for it, then for the writer ([`flush`]), so a
/// change still waiting its turn, such as a site signing its reader out, is
/// not lost.
pub(crate) fn settled(executor: &BackgroundExecutor) -> LocalBoxFuture<'static, ()> {
    let settling = MainThreadMarker::new().and_then(|main| {
        KEEPER.with(|keeper| {
            keeper
                .get()
                .and_then(|keeper| keeper.observer.get())
                .and_then(|observer| observer.settle(&store(main)))
        })
    });
    let timer = executor.timer(SETTLING);
    async move {
        if let Some(settling) = settling {
            let _ = select(settling, timer).await;
        }
    }
    .boxed_local()
}

/// Asks the user, once at a time, whether to sign pages out of their
/// session sign-ins and forget the kept ones, with all that the profiles
/// written down in `profiles` keep, and does so when they agree.
pub(crate) fn ask_to_forget(profiles: Option<PathBuf>, window: &mut Window, cx: &mut App) {
    static ASKING: AtomicBool = AtomicBool::new(false);
    if ASKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let answer = Question::new(
        "log-out",
        "Sign out of the sites kept across launches?",
        "Pages are signed out of the sign-ins this app kept, and they are forgotten. What pages with a profile of their own keep is deleted.",
        &["Sign Out", "Cancel"],
    )
    .ask(window, cx);
    let executor = cx.background_executor().clone();
    cx.foreground_executor()
        .spawn(async move {
            let agreed = answer.await.ok() == Some(0);
            ASKING.store(false, Ordering::SeqCst);
            if agreed {
                if let Some(main) = MainThreadMarker::new() {
                    super::profile::kept::sign_out_open(main);
                }
                // Together, as each begins what quitting waits for.
                let profiles =
                    profiles.map(|folder| super::profile::kept::sign_out(folder, &executor));
                futures::join!(forget(&executor), OptionFuture::from(profiles));
            }
        })
        .detach();
}

/// Signs pages out of their session sign-ins and forgets the kept ones.
fn forget(executor: &BackgroundExecutor) -> LocalBoxFuture<'static, ()> {
    let restored = restored(executor);
    let kept = KEEPER.with(|keeper| {
        keeper
            .get()
            .map(|keeper| (keeper.observer.clone(), keeper.writer.clone()))
    });
    async move {
        restored.await;
        // Handed to the writer at once, so quitting waits for it. A read
        // begun before it and back after counts as begun before.
        let (Some((observer, writer)), Some(main)) = (kept, MainThreadMarker::new()) else {
            return;
        };
        observer::sign_out(&store(main));
        match (observer.get(), writer) {
            (Some(observer), _) => observer.forget(),
            // Not kept this run: the saved ones go all the same, through
            // the writer quitting waits for.
            (None, Some(writer)) => writer.forget(),
            (None, None) => {},
        }
    }
    .boxed_local()
}

/// Waits a moment for the last kept sign-ins to be saved, and a sign-out to
/// be written down, as the app quits.
pub(crate) fn flush() {
    super::profile::kept::flush();
    KEEPER.with(|keeper| {
        if let Some(writer) = keeper.get().and_then(|keeper| keeper.writer.as_ref()) {
            writer.flush();
        }
    });
}
