//! Which profiles have a store WebKit keeps, so signing out clears each of
//! them: a file for each, named by its identifier and written before the
//! store is made. A store that could not be written down is not made.

#![allow(
    unsafe_code,
    reason = "WebKit's data stores; each call says why it is sound"
)]

use {
    super::Store,
    block2::RcBlock,
    futures::{FutureExt as _, future::LocalBoxFuture},
    gpui_kit::BackgroundExecutor,
    objc2::MainThreadMarker,
    objc2_foundation::{NSDate, NSUUID},
    objc2_web_kit::WKWebsiteDataStore,
    std::{
        fs, io,
        path::{Path, PathBuf},
    },
};

/// Beside the folders of the mods' storage, none of which is ever named with
/// a dot.
const FOLDER: &str = ".profiles";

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
    let writing = executor.spawn(async move {
        let folder = folder.ok_or_else(|| io::Error::other("no folder to keep it in"))?;
        write(&folder, identifier)
    });
    async move {
        match writing.await {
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
/// too: they are signed out once they load again.
pub(in crate::browser) fn sign_out(
    folder: PathBuf,
    executor: &BackgroundExecutor,
) -> LocalBoxFuture<'static, ()> {
    let reading = executor.spawn(async move { read(&folder) });
    async move {
        let identifiers = reading.await.unwrap_or_else(|error| {
            tracing::warn!("browser: profiles were not signed out: {error}");
            Vec::new()
        });
        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        if objc2::available!(macos = 14.0) {
            for identifier in identifiers {
                clear(identifier, main);
            }
        }
    }
    .boxed_local()
}

/// Deletes everything in the store. The store itself stays, as a page may be
/// using it, and so does its file.
fn clear(identifier: [u8; 16], main: MainThreadMarker) {
    // SAFETY: on the main thread, on macOS 14 or later, with an identifier
    // that is not zero, being part of a hash.
    let store = unsafe {
        WKWebsiteDataStore::dataStoreForIdentifier(&NSUUID::from_bytes(identifier), main)
    };
    let held = store.clone();
    // Holds the store until WebKit is done with it.
    let done = RcBlock::new(move || {
        let _ = &held;
    });
    // SAFETY: on the main thread, with WebKit's own list of kinds.
    unsafe {
        store.removeDataOfTypes_modifiedSince_completionHandler(
            &WKWebsiteDataStore::allWebsiteDataTypes(main),
            &NSDate::distantPast(),
            &done,
        );
    }
}

fn write(folder: &Path, identifier: [u8; 16]) -> io::Result<()> {
    let folder = folder.join(FOLDER);
    fs::create_dir_all(&folder)?;
    fs::write(
        folder.join(format!("{:032x}", u128::from_be_bytes(identifier))),
        [],
    )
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
    fn a_store_that_cannot_be_written_down_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        fs::write(&file, []).unwrap();
        assert!(write(&file, [1; 16]).is_err());
    }
}
