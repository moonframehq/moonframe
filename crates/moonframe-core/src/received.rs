//! Windows someone else sent: mods that run confined.
//!
//! A received mod is code its reader never saw, so it runs with nothing of
//! the app's to read, open or send to. Its name says what it is
//! (`received:<id>`), which only the host gives
//! ([`crate::entries::Entries::add_received`]): nothing the mod writes can
//! take the mark off, and a reload, a mounted copy and the components it
//! draws all keep it.
//!
//! What it may not do is decided in one place each:
//!
//! - **read**: `app` holds only [`APP`] ([`crate::module`]'s lens);
//! - **hear or claim**: it subscribes to nothing, takes no window-wide keys
//!   or pastes, asks for no region or tab, and offers agents nothing
//!   (`module/confine.rs`);
//! - **draw**: no page, shell, file, remote picture or other mod, and a map only from
//!   the app's own providers that take no key
//!   (`node/read/confined.rs`), and drag only within itself
//!   ([`crate::entries::carries_to`]);
//! - **send**: only to itself, the components it drew included
//!   ([`reaches`]), and its controls run no app command.

use crate::entries::{RECEIVED, TRYOUT};

/// The keys of `app` a received mod sees: the window's size and state, and
/// the theme. Any other reads as nil, as a key the app does not share.
pub(crate) const APP: &[&str] = &["appearance", "dark", "window"];

/// Whose code a module runs, as the key it is kept under says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Origin {
    /// The app's, its packages' or the user's own.
    #[default]
    App,
    /// Someone else's: confined.
    Received,
    /// A folder tried in a scratch window: nothing it keeps is saved.
    Scratch,
}

impl Origin {
    pub(crate) fn of(key: &str) -> Self {
        if home(key).is_some() {
            Self::Received
        } else if crate::entries::is_scratch(key) {
            Self::Scratch
        } else {
            Self::App
        }
    }
}

/// The received mod, or the mounted copy of one, that `key` is or was drawn
/// by: `received:trip#main` for `received:trip#main/tabs#top`. A copy is
/// kept under what mounted it when that is a preview or a scratch mod, so
/// the mark is looked for in each part of the key.
pub(crate) fn home(key: &str) -> Option<&str> {
    let mut end = 0;
    for part in key.split('/') {
        end += part.len();
        if part
            .split_once(':')
            .is_some_and(|(ns, _)| matches!(ns, RECEIVED | TRYOUT))
        {
            return key.get(..end);
        }
        end += 1;
    }
    None
}

/// Whether a send from the received mod at `home` may go to `to`, already
/// resolved: itself, and what it drew.
pub(crate) fn reaches(home: &str, to: &str) -> bool {
    to.strip_prefix(home)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_covers_copies_and_components_at_any_depth() {
        for (key, expected) in [
            ("received:trip", "received:trip"),
            ("received:trip#main", "received:trip#main"),
            ("received:trip/tabs#top", "received:trip"),
            ("received:trip#main/tabs#top/card#1", "received:trip#main"),
            ("demo:x/received:trip#1/tabs#top", "demo:x/received:trip#1"),
            ("scratch:x/received:trip#1", "scratch:x/received:trip#1"),
        ] {
            assert_eq!(home(key), Some(expected), "{key}");
            assert_eq!(Origin::of(key), Origin::Received, "{key}");
        }
        for key in [
            "shell",
            "received",
            "receivedtrip",
            "acme:received",
            "scratch:x",
        ] {
            assert_eq!(home(key), None, "{key}");
        }
    }

    #[test]
    fn a_name_that_only_starts_alike_is_out_of_reach() {
        let home = "received:trip";
        assert!(reaches(home, home));
        assert!(reaches(home, "received:trip/tabs#top"));
        for to in [
            "received:trip2",
            "received:trip#main",
            "shell",
            "provider:shell",
            "",
        ] {
            assert!(!reaches(home, to), "{to}");
        }
    }
}
