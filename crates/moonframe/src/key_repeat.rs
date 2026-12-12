//! Whether the key being handled now is a held key's repeat, for keys and
//! menu items that act once per press (`once`). macOS
//! says so of the key event it is delivering; elsewhere every key is taken
//! as a press, so far.
//!
//! A key that acted once is remembered for the rest of its press, so its
//! repeats go nowhere even after what took it is gone: an overlay that
//! Enter closed must not hand Enter's repeats to the page behind.

use std::cell::RefCell;

thread_local! {
    /// The key whose press acted once, until another key is pressed.
    static ACTED_ONCE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Whether the keystroke of `key` being handled is the repeat of a press
/// that acted once, to be swallowed. A new press forgets the last one.
pub(crate) fn swallowed(key: &str) -> bool {
    ACTED_ONCE.with_borrow_mut(|acted| {
        if !repeating() {
            *acted = None;
            return false;
        }
        acted.as_deref() == Some(key)
    })
}

/// `key`'s press acted once: its repeats are swallowed from now on.
pub(crate) fn acted_once(key: &str) {
    ACTED_ONCE.set(Some(key.to_owned()));
}

#[cfg(test)]
thread_local! {
    /// In a test, whether the keys it types are repeats.
    pub(crate) static TYPED_AS_REPEATS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the keystroke being handled is a repeat of a held key.
pub(crate) fn repeating() -> bool {
    #[cfg(target_os = "macos")]
    let repeating = macos::repeating();
    #[cfg(not(target_os = "macos"))]
    let repeating = false;
    #[cfg(test)]
    let repeating = repeating || TYPED_AS_REPEATS.get();
    repeating
}

#[cfg(target_os = "macos")]
mod macos {
    use {
        objc2::MainThreadMarker,
        objc2_app_kit::{NSApplication, NSEventType},
    };

    pub(super) fn repeating() -> bool {
        let Some(main) = MainThreadMarker::new() else {
            return false;
        };
        let Some(event) = NSApplication::sharedApplication(main).currentEvent() else {
            return false;
        };
        // Only a key event can be a repeat; asking another raises.
        event.r#type() == NSEventType::KeyDown && event.isARepeat()
    }
}
