//! Whether this build is signed, which on macOS decides where it keeps
//! sign-ins: the Keychain asks about an unsigned build again after every
//! rebuild, so such a build keeps them in a private `0600` file.
//!
//! Signed releases from before [`SIGNED`] kept them in that file as well, so
//! the first read from the Keychain moves in what the file has ([`adopt`]).

use {
    secrecy::{ExposeSecret, SecretString},
    std::fmt::Display,
};

/// Set by the release workflow alone, where it signs the app afterwards
/// (`signed` in `.github/workflows/package.yml` and `products.yml`).
pub const SIGNED: bool = match option_env!("MOONFRAME_SIGNED_BUILD") {
    Some(value) => !value.is_empty(),
    None => false,
};

/// Whether a private file may be left from before this build used the
/// Keychain. Elsewhere the file is a choice of the user's, never moved.
pub const ADOPTS: bool = SIGNED && cfg!(target_os = "macos");

/// What the Keychain `kept`, or else what `read` finds in the private file,
/// moved: `keep` saves it in the Keychain, and only then `drop` removes the
/// file. One that could not be saved is still answered, and stays where it is.
///
/// A file that could not be removed is tried again on the next read, while it
/// holds what the Keychain does. One that differs is left alone: an unsigned
/// build of the same app keeps its own sign-ins there.
pub fn adopt<E: Display>(
    kept: Option<SecretString>,
    read: impl FnOnce() -> Result<Option<SecretString>, E>,
    keep: impl FnOnce(&SecretString) -> Result<(), E>,
    drop: impl FnOnce() -> Result<(), E>,
) -> Result<Option<SecretString>, E> {
    if let Some(kept) = kept {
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
    if let Err(error) = keep(&found) {
        tracing::warn!("sign-ins stay in their private file: {error}");
    } else if let Err(error) = drop() {
        tracing::warn!("sign-ins are in the Keychain, and still in their private file: {error}");
    }
    Ok(Some(found))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::cell::RefCell};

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
        let kept = keychain.borrow().as_ref().map(secret);
        let answer = adopt(
            kept,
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
        let answer = adopt(
            None,
            || Err("not yours"),
            |_| panic!("saved"),
            || panic!("removed"),
        );
        assert_eq!(answer.unwrap_err(), "not yours");
    }
}
