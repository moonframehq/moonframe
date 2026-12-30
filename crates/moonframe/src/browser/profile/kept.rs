//! Which profiles have a store WebKit keeps, so signing out clears each of
//! them: a file for each, named by its identifier and written before the
//! store is made. A store that could not be written down is not made.
//!
//! The file says [`LEAVING`] from when the person signs out until WebKit has
//! deleted what the store keeps, so quitting in between only puts it off: no
//! page is given a store that is still to be cleared.
//!
//! Beside each is a file that says which mod's it is: a mod has [`MOST`] at
//! most, and those of one that is uninstalled are cleared. Their marks stay,
//! so a mod that takes its name later starts signed out.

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
        io::{self, Write as _},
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

/// The ending of the file that says whose a store is.
const OWNER: &str = "mod";

/// The most stores one mod's pages may have kept: past it, a profile lasts
/// while its page is open.
const MOST: usize = 8;

/// How long quitting waits for the stores to be marked.
const FLUSH: Duration = Duration::from_secs(1);

/// Hears that the last sign-out marked its stores.
static MARKING: Mutex<Option<mpsc::Receiver<()>>> = Mutex::new(None);

/// Where a mod's stores are written down.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    folder: PathBuf,
    /// The mod, for all of its instances (`name#instance`).
    owner: String,
}

/// Component paths and instances have distinct stores, but share their
/// mod's budget and lifetime. Older labels may still include a path.
fn owning_mod(owner: &str) -> &str {
    owner.split(['/', '#']).next().unwrap_or(owner)
}

impl Place {
    pub(in crate::browser) fn new(folder: &Path, owner: &str) -> Self {
        Self {
            folder: folder.to_owned(),
            owner: owning_mod(owner).to_owned(),
        }
    }
}

thread_local! {
    /// The stores that last while their pages are open, which no file names.
    static FLEETING: RefCell<Vec<Weak<WKWebsiteDataStore>>> = const { RefCell::new(Vec::new()) };
}

/// `store`, once it is written down in `place` if WebKit will keep it: one
/// that cannot be lasts while the page is open.
pub(in crate::browser) fn written_down(
    store: Store,
    place: Option<Place>,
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
            let place = place.ok_or_else(|| io::Error::other("no folder to keep it in"))?;
            prepare(&place, identifier).map(|mark| mark.map(|mark| (place, mark)))
        });
        let cleared = match writing.await {
            Ok(None) => Ok(()),
            Ok(Some((place, mark))) => match cleared(identifier).await {
                Ok(()) => {
                    executor
                        .spawn(async move { restore(&place, identifier, &mark) })
                        .await
                },
                Err(error) => Err(error),
            },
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
    clear_kept(folder, None, executor)
}

/// Deletes what the profiles of `mods`, now uninstalled, keep. A page of
/// theirs may still be open, so they are cleared again before any other page
/// is given one.
pub(in crate::browser) fn uninstalled(
    folder: PathBuf,
    mods: Vec<String>,
    executor: &BackgroundExecutor,
) -> LocalBoxFuture<'static, ()> {
    clear_kept(folder, Some(mods), executor)
}

/// Marks the stores of `mods`, to be cleared before a page is given one.
pub(in crate::browser) fn to_sign_out(folder: &Path, mods: &[String]) {
    if let Err(error) = mark(folder, Some(mods)) {
        eprintln!("What its browser profiles keep was not marked to be deleted: {error}");
    }
}

/// Marks and clears the stores written down in `folder`, or only those of
/// `mods`, whose marks stay.
fn clear_kept(
    folder: PathBuf,
    mods: Option<Vec<String>>,
    executor: &BackgroundExecutor,
) -> LocalBoxFuture<'static, ()> {
    let (marked, marking) = mpsc::channel();
    *MARKING.lock().unwrap_or_else(PoisonError::into_inner) = Some(marking);
    let reading = executor.spawn({
        let folder = folder.clone();
        async move {
            let identifiers = mark(&folder, mods.as_deref());
            // Nobody waits unless the app is quitting.
            let _ = marked.send(());
            identifiers
        }
    });
    async move {
        let identifiers = reading.await.unwrap_or_else(|error| {
            tracing::warn!("browser: profiles were not signed out: {error}");
            Vec::new()
        });
        // Keep the marks until reuse. A still-open page can write new data
        // even after this clear, and a later uninstall must not lose its mark.
        let clearing = identifiers.into_iter().map(cleared);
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

/// Deletes everything in the store `identifier`.
async fn cleared(identifier: [u8; 16]) -> io::Result<()> {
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
        .map_err(|_| io::Error::other("WebKit did not say it was cleared"))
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

fn owner(folder: &Path, identifier: [u8; 16]) -> PathBuf {
    file(folder, identifier).with_extension(OWNER)
}

/// Serialize admission, restoration and removal across both the app and
/// CLI. Only background tasks and the standalone CLI touch these files.
/// No lock spans WebKit work.
fn lock(folder: &Path) -> io::Result<fs::File> {
    let root = folder.join(FOLDER);
    fs::create_dir_all(&root)?;
    let lock = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(root.join(".lock"))?;
    lock.lock()?;
    Ok(lock)
}

/// Older versions recorded only the opaque store identifier. Remember
/// removals by mod until its old stores reveal their owner on first use.
fn retired(folder: &Path, name: &str) -> PathBuf {
    file(folder, super::identifier(folder, name, "")).with_extension("retired")
}

fn check_room(place: &Place) -> io::Result<()> {
    if kept_by(place)? < MOST {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "`{}` already keeps {MOST} profiles",
        place.owner
    )))
}

/// Never truncate an existing sign-out mark while replacing it. A crash
/// between truncation and writing would make a signed-out store look live.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let root = path
        .parent()
        .ok_or_else(|| io::Error::other("missing profile folder"))?;
    let mut temp = tempfile::NamedTempFile::new_in(root)?;
    temp.write_all(bytes)?;
    temp.persist(path).map_err(|err| err.error)?;
    Ok(())
}

/// A nonempty mark must survive until WebKit confirms the clear. Record a
/// new value on each removal so a late completion cannot undo a newer one.
fn leave(path: &Path) -> io::Result<()> {
    let mut mark = LEAVING.to_vec();
    mark.extend_from_slice(&NSUUID::new().as_bytes());
    replace(path, &mark)
}

fn prepare(place: &Place, identifier: [u8; 16]) -> io::Result<Option<Vec<u8>>> {
    let folder = &place.folder;
    let _lock = lock(folder)?;
    let path = file(folder, identifier);
    let label = owner(folder, identifier);
    let exists = path.try_exists()?;
    let known = label.try_exists()?;
    if known && owning_mod(&fs::read_to_string(&label)?) != place.owner {
        return Err(io::Error::other("the profile owner changed"));
    }
    if exists && known && fs::metadata(&path)?.len() == 0 {
        return Ok(None);
    }
    // Both new and previously uncounted stores take a slot. Do not adopt a
    // legacy store before recording its pending clear, even across a crash.
    check_room(place)?;
    if exists && !known && retired(folder, &place.owner).try_exists()? {
        leave(&path)?;
    }
    if !known {
        replace(&label, place.owner.as_bytes())?;
    }
    if !exists {
        replace(&path, &[])?;
        return Ok(None);
    }
    let mark = fs::read(path)?;
    Ok((!mark.is_empty()).then_some(mark))
}

/// Two restores can have observed the same free slot before their clears.
/// Count again under the lock at the point the store becomes persistent.
fn restore(place: &Place, identifier: [u8; 16], mark: &[u8]) -> io::Result<()> {
    let _lock = lock(&place.folder)?;
    let path = file(&place.folder, identifier);
    let current = fs::read(&path)?;
    if current.is_empty() {
        return Ok(());
    }
    if current != mark {
        return Err(io::Error::other("the profile was signed out again"));
    }
    check_room(place)?;
    replace(&path, &[])
}

fn kept_by(place: &Place) -> io::Result<usize> {
    let folder = &place.folder;
    let mut count = 0;
    for id in read(folder)? {
        let label = owner(folder, id);
        if label.try_exists()?
            && owning_mod(&fs::read_to_string(label)?) == place.owner
            && fs::metadata(file(folder, id))?.len() == 0
        {
            count += 1;
            if count == MOST {
                break;
            }
        }
    }
    Ok(count)
}

/// Mark the stores before asking WebKit to clear them. Only a real removal
/// needs a legacy tombstone, and only while unlabelled stores still exist.
fn mark(folder: &Path, mods: Option<&[String]>) -> io::Result<Vec<[u8; 16]>> {
    if mods.is_some_and(<[String]>::is_empty) || !folder.join(FOLDER).try_exists()? {
        return Ok(Vec::new());
    }
    let _lock = lock(folder)?;
    let mut identifiers = Vec::new();
    let mut legacy = false;
    for id in read(folder)? {
        if let Some(mods) = mods {
            let label = owner(folder, id);
            if !label.try_exists()? {
                legacy = true;
                continue;
            }
            let recorded = fs::read_to_string(label)?;
            if !mods.iter().any(|name| name == owning_mod(&recorded)) {
                continue;
            }
        }
        identifiers.push(id);
        if let Err(error) = leave(&file(folder, id)) {
            tracing::warn!("browser: a sign-out is lost if the app quits now: {error}");
        }
    }
    if legacy && let Some(mods) = mods {
        for name in mods {
            replace(&retired(folder, name), &[])?;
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

    fn write(place: &Place, id: [u8; 16]) -> io::Result<bool> {
        prepare(place, id).map(|mark| mark.is_some())
    }

    fn place(folder: &Path, owner: &str) -> Place {
        Place::new(folder, owner)
    }

    #[test]
    fn a_mod_keeps_only_so_many() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let docs = place(folder, "docs");
        for one in 0..MOST {
            write(&docs, [u8::try_from(one).unwrap() + 1; 16]).unwrap();
        }
        // An instance is its mod's too, and those there are still open.
        for docs in [
            &docs,
            &place(folder, "docs#two"),
            &place(folder, "docs/widget#main"),
            &place(folder, "docs#two/widget#main"),
        ] {
            assert!(write(docs, [0xee; 16]).is_err());
            assert!(!write(docs, [1; 16]).unwrap());
        }
        assert_eq!(read(folder).unwrap().len(), MOST);
        assert!(!write(&place(folder, "other"), [0xee; 16]).unwrap());
    }

    #[test]
    fn component_labels_share_the_mod_budget_and_removal() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let component = place(folder, "docs/widget#main");
        write(&component, [1; 16]).unwrap();
        assert_eq!(fs::read_to_string(owner(folder, [1; 16])).unwrap(), "docs");
        fs::write(owner(folder, [1; 16]), "docs/widget").unwrap();
        assert!(!write(&component, [1; 16]).unwrap());
        write(&place(folder, "docs#two/widget"), [2; 16]).unwrap();
        write(&place(folder, "other/widget"), [3; 16]).unwrap();
        assert_eq!(kept_by(&place(folder, "docs")).unwrap(), 2);
        let mut marked = mark(folder, Some(&["docs".into()])).unwrap();
        marked.sort_unstable();
        assert_eq!(marked, [[1; 16], [2; 16]]);
    }

    #[test]
    fn an_uninstalled_mod_leaves_nothing_to_the_next_of_its_name() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        write(&place(folder, "docs"), [1; 16]).unwrap();
        write(&place(folder, "docs#two"), [2; 16]).unwrap();
        write(&place(folder, "docs-more"), [3; 16]).unwrap();
        let mut marked = mark(folder, Some(&["docs".to_owned()])).unwrap();
        marked.sort_unstable();
        assert_eq!(marked, [[1; 16], [2; 16]]);
        assert!(write(&place(folder, "docs"), [1; 16]).unwrap());
        assert!(!write(&place(folder, "docs-more"), [3; 16]).unwrap());
        // They no longer count against it.
        assert_eq!(kept_by(&place(folder, "docs")).unwrap(), 0);
    }

    #[test]
    fn legacy_stores_only_sign_out_for_the_removed_mod() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        fs::create_dir_all(folder.join(FOLDER)).unwrap();
        for id in [1, 2] {
            fs::write(file(folder, [id; 16]), []).unwrap();
        }
        mark(folder, Some(&["docs".into()])).unwrap();
        let docs = place(folder, "docs/widget#two");
        assert!(!write(&place(folder, "other"), [2; 16]).unwrap());
        let pending = prepare(&docs, [1; 16]).unwrap().unwrap();
        assert!(write(&docs, [1; 16]).unwrap());
        restore(&docs, [1; 16], &pending).unwrap();
        assert!(!write(&docs, [1; 16]).unwrap());
        assert!(!write(&docs, [3; 16]).unwrap());
    }

    #[test]
    fn only_one_restore_can_take_the_last_slot() {
        let dir = tempfile::tempdir().unwrap();
        let docs = place(dir.path(), "docs");
        for id in [1, 2] {
            write(&docs, [id; 16]).unwrap();
        }
        mark(dir.path(), Some(&["docs".into()])).unwrap();
        for n in 0..MOST - 1 {
            write(&docs, [u8::try_from(n).unwrap() + 3; 16]).unwrap();
        }
        let first = prepare(&docs, [1; 16]).unwrap().unwrap();
        let second = prepare(&docs, [2; 16]).unwrap().unwrap();
        restore(&docs, [1; 16], &first).unwrap();
        assert!(restore(&docs, [2; 16], &second).is_err());
        assert!(write(&docs, [2; 16]).is_err());
        assert!(!write(&docs, [1; 16]).unwrap());
        assert_eq!(kept_by(&docs).unwrap(), MOST);
    }

    #[test]
    fn a_late_clear_cannot_undo_another_removal() {
        let dir = tempfile::tempdir().unwrap();
        let docs = place(dir.path(), "docs");
        write(&docs, [1; 16]).unwrap();
        mark(dir.path(), None).unwrap();
        let first = prepare(&docs, [1; 16]).unwrap().unwrap();
        mark(dir.path(), Some(&["docs".into()])).unwrap();
        assert!(restore(&docs, [1; 16], &first).is_err());
        assert!(write(&docs, [1; 16]).unwrap());
    }

    #[test]
    fn every_store_written_down_is_read_back_once() {
        let folder = tempfile::tempdir().unwrap();
        assert!(read(folder.path()).unwrap().is_empty());
        for identifier in [[1; 16], [0xab; 16], [1; 16]] {
            write(&place(folder.path(), "docs"), identifier).unwrap();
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
        let docs = place(folder, "docs");
        assert!(mark(folder, None).unwrap().is_empty());
        assert!(!write(&docs, [1; 16]).unwrap());
        assert_eq!(mark(folder, None).unwrap(), [[1; 16]]);
        // Opening its page again, or another launch, does not forget it.
        for _ in 0..2 {
            assert!(write(&docs, [1; 16]).unwrap());
        }
        // One made since the person signed out has nothing to clear.
        assert!(!write(&docs, [2; 16]).unwrap());
        fs::write(file(folder, [1; 16]), []).unwrap();
        assert!(!write(&docs, [1; 16]).unwrap());
    }

    #[test]
    fn a_store_that_cannot_be_written_down_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        fs::write(&file, []).unwrap();
        assert!(write(&place(&file, "docs"), [1; 16]).is_err());
    }
}
