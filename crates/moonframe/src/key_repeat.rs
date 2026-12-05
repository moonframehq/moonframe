//! Whether the key being handled now is a held key's repeat, for keys and
//! menu items that act once per press (`once`). macOS
//! says so of the key event it is delivering; elsewhere every key is taken
//! as a press, so far.

#[cfg(test)]
thread_local! {
    /// In a test, whether the keys it types are repeats.
    pub(crate) static TYPED_AS_REPEATS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the keystroke being handled is a repeat of a held key.
pub(crate) fn repeating() -> bool {
    #[cfg(test)]
    if TYPED_AS_REPEATS.get() {
        return true;
    }
    #[cfg(target_os = "macos")]
    return macos::repeating();
    #[cfg(not(target_os = "macos"))]
    false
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
