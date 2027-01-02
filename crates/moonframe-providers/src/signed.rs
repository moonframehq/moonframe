//! Whether this build is signed, which on macOS decides where it keeps
//! sign-ins: the Keychain asks about an unsigned build again after every
//! rebuild, so such a build keeps them in a private `0600` file.
//!
//! Signed releases from before [`SIGNED`] kept them in that file as well, so
//! the first read from the Keychain moves in what the file has ([`adopt`]).

use {
    secrecy::{ExposeSecret, SecretString},
    std::{
        ffi::CStr,
        fmt::Display,
        fs::File,
        path::{Path, PathBuf},
    },
};

/// Set only where the app is signed afterwards: by the release workflow
/// (`signed` in `.github/workflows/package.yml` and `products.yml`), and by
/// `just signed-app` (`scripts/signed-app.sh`).
pub const SIGNED: bool = match option_env!("MOONFRAME_SIGNED_BUILD") {
    Some(value) => !value.is_empty(),
    None => false,
};

/// Whether a private file may be left from before this build used the
/// Keychain. Elsewhere the file is a choice of the user's, never moved.
pub const ADOPTS: bool = SIGNED && cfg!(target_os = "macos");

/// The private file's place in a move, one app at a time: a sign-out between
/// another app's read of the file and its save would otherwise be undone.
/// `None` when no lock can be had.
fn turn(folder: &Path, file: &CStr) -> Option<File> {
    let name = format!("{}.move.lock", file.to_str().ok()?);
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(name))
        .ok()?;
    lock.lock().ok()?;
    Some(lock)
}

/// Whether `file` is there. Once moved it is not, and nothing takes a turn.
fn left(folder: &Path, file: &CStr) -> bool {
    file.to_str()
        .is_ok_and(|file| folder.join(file).symlink_metadata().is_ok())
}

/// Where a sign-out notes that this app is done with the private file: what is
/// in it from then on is an unsigned build's own.
fn done(folder: &Path, file: &CStr) -> Option<PathBuf> {
    Some(folder.join(format!("{}.moved", file.to_str().ok()?)))
}

fn is_done(folder: &Path, file: &CStr) -> bool {
    done(folder, file).is_some_and(|note| note.exists())
}

/// Whether it could be noted.
fn note_done(folder: &Path, file: &CStr) -> bool {
    done(folder, file).is_some_and(|note| File::create(note).is_ok())
}

/// What the Keychain has (`kept`), or else what `read` finds in the private
/// `file` of `folder`, moved: `keep` saves it in the Keychain, and only then
/// `drop` removes the file. One that could not be saved is still answered, and
/// stays where it is.
///
/// A file that could not be removed is tried again on the next read, while it
/// holds what the Keychain does. One that differs is left alone: an unsigned
/// build of the same app keeps its own sign-ins there. After a sign-out
/// ([`change`]) the file is never read again.
pub fn adopt<E: Display>(
    (folder, file): (&Path, &CStr),
    kept: impl FnOnce() -> Result<Option<SecretString>, E>,
    read: impl FnOnce() -> Result<Option<SecretString>, E>,
    keep: impl FnOnce(&SecretString) -> Result<(), E>,
    drop: impl FnOnce() -> Result<(), E>,
) -> Result<Option<SecretString>, E> {
    if !left(folder, file) {
        return kept();
    }
    let turn = turn(folder, file);
    if is_done(folder, file) {
        return kept();
    }
    if let Some(kept) = kept()? {
        let moved =
            matches!(read(), Ok(Some(left)) if left.expose_secret() == kept.expose_secret());
        if moved && let Err(error) = drop() {
            tracing::warn!("sign-ins are still in their private file as well: {error}");
        }
        return Ok(Some(kept));
    }
    let Some(found) = read()? else {
        return Ok(None);
    };
    if turn.is_none() {
        tracing::warn!("sign-ins stay in their private file: it could not be locked");
    } else if let Err(error) = keep(&found) {
        tracing::warn!("sign-ins stay in their private file: {error}");
    } else if let Err(error) = drop() {
        tracing::warn!("sign-ins are in the Keychain, and still in their private file: {error}");
    }
    Ok(Some(found))
}

/// Changes the Keychain with `save`, never in the middle of a move by
/// [`adopt`]. `drop` then removes what the private `file` still has of it,
/// which after a sign-out (`forgets`) would bring it all back.
///
/// A file that holds something else than the Keychain (`kept`, `read`) is an
/// unsigned build's own. It stays, and is noted so that no later read moves it.
pub fn change<E: Display>(
    (folder, file): (&Path, &CStr),
    forgets: bool,
    kept: impl FnOnce() -> Result<Option<SecretString>, E>,
    read: impl FnOnce() -> Result<Option<SecretString>, E>,
    save: impl FnOnce() -> Result<(), E>,
    drop: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    if !left(folder, file) {
        save()?;
        if forgets {
            note_done(folder, file);
        }
        return Ok(());
    }
    let _turn = turn(folder, file);
    if is_done(folder, file) {
        return save();
    }
    let (kept, left) = (kept()?, read());
    let others = match (&kept, &left) {
        (Some(kept), Ok(Some(left))) => left.expose_secret() != kept.expose_secret(),
        _ => false,
    };
    if !forgets {
        // This app's own copy goes too: once the Keychain has changed, it
        // would pass for an unsigned build's, and outlive a sign-out.
        let own = !others && matches!(left, Ok(Some(_)));
        let remove = || {
            // The change is worth more than the file: it may be a renewed
            // token, and the one before it no longer works.
            if own && let Err(error) = drop() {
                tracing::warn!("sign-ins are still in their private file as well: {error}");
            }
        };
        if kept.is_none() {
            // The file may be the only copy there is.
            save()?;
            remove();
            return Ok(());
        }
        remove();
        return save();
    }
    // Noted before the Keychain is emptied, or the next read would sign in
    // with the file. When it can't be, signing out matters more than the file.
    if others && note_done(folder, file) {
        return save();
    }
    // The file goes first: with the Keychain empty, the next read would sign in
    // with it. When it can't go, nothing is signed out, and trying again can
    // still tell whose file it is.
    drop()?;
    save()?;
    note_done(folder, file);
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::{
            cell::RefCell,
            sync::{Mutex, mpsc},
            time::Duration,
        },
    };

    const FILE: &CStr = c"sign-in.json";

    /// A folder with the private file in it.
    fn folder() -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("sign-in.json"), "").unwrap();
        folder
    }

    /// What the Keychain and the file hold after a read that starts with
    /// these, and what it answered.
    fn read(
        keychain: Option<&str>,
        file: Option<&str>,
        saves: bool,
    ) -> (Option<String>, Option<String>, Option<String>) {
        let secret = |text: &String| SecretString::from(text.clone());
        let keychain = RefCell::new(keychain.map(str::to_owned));
        let file = RefCell::new(file.map(str::to_owned));
        let folder = folder();
        let answer = adopt(
            (folder.path(), FILE),
            || Ok(keychain.borrow().as_ref().map(secret)),
            || Ok(file.borrow().as_ref().map(secret)),
            |found| {
                if !saves {
                    return Err("locked");
                }
                *keychain.borrow_mut() = Some(found.expose_secret().to_owned());
                Ok(())
            },
            || {
                *file.borrow_mut() = None;
                Ok(())
            },
        );
        let answer = answer.unwrap().map(|text| text.expose_secret().to_owned());
        (answer, keychain.into_inner(), file.into_inner())
    }

    #[test]
    fn a_sign_in_moves_to_the_keychain_once_and_is_never_lost() {
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(read(None, None, true), (None, None, None));
        assert_eq!(
            read(None, Some("old"), true),
            (some("old"), some("old"), None)
        );
        // The Keychain refused it: it still works, from where it is.
        assert_eq!(
            read(None, Some("old"), false),
            (some("old"), None, some("old"))
        );
        // Moved before, but the file could not be removed then.
        assert_eq!(
            read(Some("old"), Some("old"), true),
            (some("old"), some("old"), None)
        );
        // An unsigned build's own sign-ins: neither used nor removed.
        assert_eq!(
            read(Some("new"), Some("old"), true),
            (some("new"), some("new"), some("old"))
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_an_error_and_nothing_is_saved() {
        let folder = folder();
        let answer = adopt(
            (folder.path(), FILE),
            || Ok(None),
            || Err("not yours"),
            |_| panic!("saved"),
            || panic!("removed"),
        );
        assert_eq!(answer.unwrap_err(), "not yours");
    }

    /// Another app signs out after this one read the file, before it saved.
    #[test]
    fn a_sign_out_during_a_move_is_not_undone() {
        let folder = folder();
        let place = (folder.path(), FILE);
        let keychain = Mutex::new(None::<String>);
        let (reading, read) = mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                adopt(
                    place,
                    || Ok::<_, &str>(None),
                    || {
                        reading.send(()).unwrap();
                        std::thread::sleep(Duration::from_millis(100));
                        Ok(Some("old".into()))
                    },
                    |found| {
                        *keychain.lock().unwrap() = Some(found.expose_secret().to_owned());
                        Ok(())
                    },
                    || Ok(()),
                )
                .unwrap();
            });
            read.recv().unwrap();
            let forget = || {
                *keychain.lock().unwrap() = None;
                Ok::<_, &str>(())
            };
            let kept = || Ok(keychain.lock().unwrap().clone().map(Into::into));
            change(
                place,
                true,
                kept,
                || Ok(Some("old".into())),
                forget,
                || Ok(()),
            )
            .unwrap();
        });
        assert_eq!(keychain.into_inner().unwrap(), None);
    }

    #[test]
    fn without_a_private_file_only_the_keychain_is_used() {
        let folder = tempfile::tempdir().unwrap();
        let place = (folder.path(), FILE);
        let kept = adopt(
            place,
            || Ok::<_, &str>(Some("new".into())),
            || panic!("read"),
            |_| panic!("saved"),
            || panic!("removed"),
        );
        assert_eq!(kept.unwrap().unwrap().expose_secret(), "new");
        assert_eq!(folder.path().read_dir().unwrap().count(), 0);
        let save = || Ok::<_, &str>(());
        change(
            place,
            true,
            || panic!("kept"),
            || panic!("read"),
            save,
            || panic!("removed"),
        )
        .unwrap();
        // An unsigned build signs in after that: it is not this app's.
        std::fs::write(folder.path().join("sign-in.json"), "").unwrap();
        assert!(next_read(folder.path()).is_none());
    }

    /// What a read answers with an empty Keychain and `theirs` in the file.
    fn next_read(folder: &Path) -> Option<SecretString> {
        adopt(
            (folder, FILE),
            || Ok::<_, &str>(None),
            || Ok(Some("theirs".into())),
            |_| Ok(()),
            || Ok(()),
        )
        .unwrap()
    }

    /// Whether a change with these in the Keychain and the file removes the
    /// file.
    fn removes(folder: &Path, forgets: bool, keychain: Option<&str>, file: &str) -> bool {
        let removed = RefCell::new(false);
        change(
            (folder, FILE),
            forgets,
            || Ok::<_, &str>(keychain.map(Into::into)),
            || Ok(Some(file.into())),
            || Ok(()),
            || {
                *removed.borrow_mut() = true;
                Ok(())
            },
        )
        .unwrap();
        removed.into_inner()
    }

    /// Signs out: whether the file was removed, and what the next read finds
    /// if it was not.
    fn sign_out(folder: &Path, keychain: Option<&str>, file: &str) -> (bool, Option<String>) {
        let removed = removes(folder, true, keychain, file);
        let next = next_read(folder).map(|text| text.expose_secret().to_owned());
        (removed, next)
    }

    #[test]
    fn a_change_removes_this_app_s_own_copy_while_it_can_be_told() {
        assert!(removes(folder().path(), false, Some("mine"), "mine"));
        assert!(removes(folder().path(), false, None, "mine"));
        assert!(!removes(folder().path(), false, Some("mine"), "theirs"));
    }

    #[test]
    fn a_sign_out_leaves_an_unsigned_build_s_file_and_never_uses_it() {
        assert_eq!(
            sign_out(folder().path(), Some("mine"), "theirs"),
            (false, None)
        );
        // A copy of its own goes, moved or not.
        assert_eq!(
            sign_out(folder().path(), Some("mine"), "mine"),
            (true, None)
        );
        assert_eq!(sign_out(folder().path(), None, "mine"), (true, None));
    }

    #[cfg(unix)]
    #[test]
    fn a_sign_out_that_cannot_be_noted_removes_the_file() {
        let folder = folder();
        // No file can be made in the note's place.
        std::os::unix::fs::symlink(
            folder.path().join("none/none"),
            folder.path().join("sign-in.json.moved"),
        )
        .unwrap();
        assert!(sign_out(folder.path(), Some("mine"), "theirs").0);
    }

    /// It says so, and the next try does all of it.
    #[test]
    fn a_sign_out_whose_file_cannot_be_removed_changes_nothing() {
        let folder = folder();
        let answer = change(
            (folder.path(), FILE),
            true,
            || Ok(Some("mine".into())),
            || Ok(Some("mine".into())),
            || panic!("the Keychain is emptied"),
            || Err("stuck"),
        );
        assert_eq!(answer.unwrap_err(), "stuck");
        assert_eq!(sign_out(folder.path(), Some("mine"), "mine"), (true, None));
    }

    /// It is stopped between the two at worst, and the file is gone by then.
    #[test]
    fn a_copy_goes_before_the_keychain_changes_and_the_only_one_after() {
        for (forgets, keychain, order) in [
            (true, Some("mine"), ["file", "keychain"]),
            (false, Some("mine"), ["file", "keychain"]),
            (false, None, ["keychain", "file"]),
        ] {
            let folder = folder();
            let steps = RefCell::new(Vec::new());
            let step = |name| {
                steps.borrow_mut().push(name);
                Ok::<_, &str>(())
            };
            change(
                (folder.path(), FILE),
                forgets,
                || Ok(keychain.map(Into::into)),
                || Ok(Some("mine".into())),
                || step("keychain"),
                || step("file"),
            )
            .unwrap();
            assert_eq!(steps.into_inner(), order, "{forgets} {keychain:?}");
        }
    }

    /// The Keychain never took what the file has, and still takes nothing.
    #[test]
    fn a_change_that_is_not_saved_leaves_the_only_copy() {
        let folder = folder();
        let answer = change(
            (folder.path(), FILE),
            false,
            || Ok(None),
            || Ok(Some("mine".into())),
            || Err("locked"),
            || panic!("removed"),
        );
        assert_eq!(answer.unwrap_err(), "locked");
    }

    /// A renewed token is saved though the file is stuck: the old one is spent.
    #[test]
    fn a_change_is_saved_when_the_file_cannot_be_removed() {
        let folder = folder();
        let saved = RefCell::new(false);
        change(
            (folder.path(), FILE),
            false,
            || Ok(Some("mine".into())),
            || Ok(Some("mine".into())),
            || {
                *saved.borrow_mut() = true;
                Ok(())
            },
            || Err("stuck"),
        )
        .unwrap();
        assert!(saved.into_inner());
    }
}
