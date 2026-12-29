//! Which profiles have a store WebKit keeps, so signing out clears each of
//! them: a file for each, named by its identifier and written before the
//! store is made. A store that could not be written down is not made.
//!
//! The file says [`LEAVING`] from when the person signs out until WebKit has
//! deleted what the store keeps, so quitting in between only puts it off: no
//! page is given a store that is still to be cleared.

#![allow(
    unsafe_code,
    reason = "WebKit's data stores; each call says why it is sound"
)]

use {
    super::Store,
    block2::RcBlock,
    futures::{FutureExt as _, channel::oneshot, future::LocalBoxFuture},
    gpui_kit::BackgroundExecutor,
    objc2::{
        MainThreadMarker,
        rc::{Retained, Weak},
    },
    objc2_foundation::{NSDate, NSUUID},
    objc2_web_kit::{WKWebView, WKWebsiteDataStore},
    std::{
        cell::{Cell, RefCell},
        fs,
        io::{self, Read as _},
        path::{Path, PathBuf},
        sync::{Mutex, PoisonError, mpsc},
        time::Duration,
    },
};

/// Beside the folders of the mods' storage, none of which is ever named with
/// a dot.
const FOLDER: &str = ".profiles";

/// What the file of a store that is to be cleared holds; others are empty.
const LEAVING: &[u8] = b"sign out";

/// How long quitting waits for the stores to be marked.
const FLUSH: Duration = Duration::from_secs(1);

/// Hears that the last sign-out marked its stores.
static MARKING: Mutex<Option<mpsc::Receiver<()>>> = Mutex::new(None);

thread_local! {
    /// The stores that last while their pages are open, which no file names.
    static FLEETING: RefCell<Vec<Weak<WKWebsiteDataStore>>> = const { RefCell::new(Vec::new()) };
}

/// `store`, once it is written down in `folder` if WebKit will keep it: one
/// that cannot be lasts while the page is open.
pub(in crate::browser) fn written_down(
    store: Store,
    folder: Option<PathBuf>,
    executor: &BackgroundExecutor,
) -> LocalBoxFuture<'static, Store> {
    let Store::Own(identifier) = store else {
        return futures::future::ready(store).boxed_local();
    };
    // Before macOS 14 the page keeps nothing (see `Store::apply`).
    if !objc2::available!(macos = 14.0) {
        return futures::future::ready(Store::Fleeting).boxed_local();
    }
    let executor = executor.clone();
    async move {
        let writing = executor.spawn(async move {
            let folder = folder.ok_or_else(|| io::Error::other("no folder to keep it in"))?;
            write(&folder, identifier).map(|leaving| leaving.then_some(folder))
        });
        let cleared = match writing.await {
            Ok(None) => Ok(()),
            Ok(Some(folder)) => cleared(folder, identifier, &executor).await,
            Err(error) => Err(error),
        };
        match cleared {
            Ok(()) => store,
            Err(error) => {
                tracing::warn!("browser: this profile lasts while its page is open: {error}");
                Store::Fleeting
            },
        }
    }
    .boxed_local()
}

/// Deletes what every profile written down in `folder` keeps, open pages'
/// too: they are signed out once they load again. Begun at once, so that
/// quitting waits for the marks ([`flush`]).
pub(in crate::browser) fn sign_out(
    folder: PathBuf,
    executor: &BackgroundExecutor,
) -> LocalBoxFuture<'static, ()> {
    let (marked, marking) = mpsc::channel();
    *MARKING.lock().unwrap_or_else(PoisonError::into_inner) = Some(marking);
    let reading = executor.spawn({
        let folder = folder.clone();
        async move {
            let identifiers = mark(&folder);
            // Nobody waits unless the app is quitting.
            let _ = marked.send(());
            identifiers
        }
    });
    let executor = executor.clone();
    async move {
        let identifiers = reading.await.unwrap_or_else(|error| {
            tracing::warn!("browser: profiles were not signed out: {error}");
            Vec::new()
        });
        let clearing = identifiers
            .into_iter()
            .map(|identifier| cleared(folder.clone(), identifier, &executor));
        for error in futures::future::join_all(clearing)
            .await
            .into_iter()
            .filter_map(Result::err)
        {
            tracing::warn!("browser: a profile is signed out when it next opens: {error}");
        }
    }
    .boxed_local()
}

/// Notes that the store of `view` is kept nowhere, for [`sign_out_open`].
pub(in crate::browser) fn is_fleeting(view: &WKWebView) {
    // SAFETY: on the main thread, where a view is.
    let store = unsafe { view.configuration().websiteDataStore() };
    FLEETING.with_borrow_mut(|stores| {
        stores.retain(|store| store.load().is_some());
        stores.push(Weak::from_retained(&store));
    });
}

/// Deletes what the open pages' profiles that are kept nowhere hold.
pub(in crate::browser) fn sign_out_open(main: MainThreadMarker) {
    for store in open() {
        // It goes with the page or the app, so nobody waits for the answer.
        drop(clear(store, main));
    }
}

fn open() -> Vec<Retained<WKWebsiteDataStore>> {
    FLEETING.with_borrow(|stores| stores.iter().filter_map(Weak::load).collect())
}

/// Waits a moment for the stores a sign-out just asked for to be marked, as
/// the app quits.
pub(in crate::browser) fn flush() {
    let marking = MARKING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(marking) = marking {
        // An error is a sender that is gone: nothing is left to wait for.
        let _ = marking.recv_timeout(FLUSH);
    }
}

/// Deletes everything in a marked store, then takes the mark off.
async fn cleared(
    folder: PathBuf,
    identifier: [u8; 16],
    executor: &BackgroundExecutor,
) -> io::Result<()> {
    let unsupported = || io::Error::from(io::ErrorKind::Unsupported);
    let deleted = {
        let main = MainThreadMarker::new().ok_or_else(unsupported)?;
        if !objc2::available!(macos = 14.0) {
            return Err(unsupported());
        }
        // SAFETY: on the main thread, on macOS 14 or later, with an
        // identifier that is not zero, being part of a hash.
        let store = unsafe {
            WKWebsiteDataStore::dataStoreForIdentifier(&NSUUID::from_bytes(identifier), main)
        };
        clear(store, main)
    };
    deleted
        .await
        .map_err(|_| io::Error::other("WebKit did not say it was cleared"))?;
    executor
        .spawn(async move { fs::write(file(&folder, identifier), []) })
        .await
}

/// Deletes everything in the store. The store itself stays, as a page may be
/// using it, and so does its file. Answers once WebKit has.
fn clear(store: Retained<WKWebsiteDataStore>, main: MainThreadMarker) -> oneshot::Receiver<()> {
    let held = store.clone();
    let (sender, deleted) = oneshot::channel();
    let sender = Cell::new(Some(sender));
    // Holds the store until WebKit is done with it.
    let done = RcBlock::new(move || {
        let _ = &held;
        if let Some(sender) = sender.take() {
            // Nobody waits for it when the page closed meanwhile.
            let _ = sender.send(());
        }
    });
    // SAFETY: on the main thread, with WebKit's own list of kinds.
    unsafe {
        store.removeDataOfTypes_modifiedSince_completionHandler(
            &WKWebsiteDataStore::allWebsiteDataTypes(main),
            &NSDate::distantPast(),
            &done,
        );
    }
    deleted
}

fn file(folder: &Path, identifier: [u8; 16]) -> PathBuf {
    let name = format!("{:032x}", u128::from_be_bytes(identifier));
    folder.join(FOLDER).join(name)
}

/// Writes a store down, and says whether it is still to be cleared.
fn write(folder: &Path, identifier: [u8; 16]) -> io::Result<bool> {
    fs::create_dir_all(folder.join(FOLDER))?;
    let mut file = fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(file(folder, identifier))?;
    // Any content is a mark, one cut short by a crash too.
    Ok(file.read(&mut [0])? > 0)
}

/// Marks every store written down as to be cleared, and lists them.
fn mark(folder: &Path) -> io::Result<Vec<[u8; 16]>> {
    let identifiers = read(folder)?;
    for identifier in &identifiers {
        // One that cannot be marked is still cleared now.
        if let Err(error) = fs::write(file(folder, *identifier), LEAVING) {
            tracing::warn!("browser: a sign-out is lost if the app quits now: {error}");
        }
    }
    Ok(identifiers)
}

fn read(folder: &Path) -> io::Result<Vec<[u8; 16]>> {
    let kept = match fs::read_dir(folder.join(FOLDER)) {
        Ok(kept) => kept,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut identifiers = Vec::new();
    for entry in kept {
        let name = entry?.file_name();
        // Another file, such as Finder's own, names no store.
        if let Some(name) = name.to_str()
            && name.len() == 32
            && let Ok(identifier) = u128::from_str_radix(name, 16)
        {
            identifiers.push(identifier.to_be_bytes());
        }
    }
    Ok(identifiers)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_store_written_down_is_read_back_once() {
        let folder = tempfile::tempdir().unwrap();
        assert!(read(folder.path()).unwrap().is_empty());
        for identifier in [[1; 16], [0xab; 16], [1; 16]] {
            write(folder.path(), identifier).unwrap();
        }
        fs::write(folder.path().join(FOLDER).join(".DS_Store"), []).unwrap();
        let mut identifiers = read(folder.path()).unwrap();
        identifiers.sort_unstable();
        assert_eq!(identifiers, [[1; 16], [0xab; 16]]);
    }

    #[test]
    fn a_store_is_to_be_cleared_until_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        assert!(mark(folder).unwrap().is_empty());
        assert!(!write(folder, [1; 16]).unwrap());
        assert_eq!(mark(folder).unwrap(), [[1; 16]]);
        // Opening its page again, or another launch, does not forget it.
        for _ in 0..2 {
            assert!(write(folder, [1; 16]).unwrap());
        }
        // One made since the person signed out has nothing to clear.
        assert!(!write(folder, [2; 16]).unwrap());
        fs::write(file(folder, [1; 16]), []).unwrap();
        assert!(!write(folder, [1; 16]).unwrap());
    }

    #[test]
    fn a_store_that_cannot_be_written_down_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        fs::write(&file, []).unwrap();
        assert!(write(&file, [1; 16]).is_err());
    }
}
