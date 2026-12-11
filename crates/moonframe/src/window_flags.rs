//! A mod's window kept above every app (`app:window` with `on_top`) or left
//! out of screen captures, recordings and screen sharing (`private`), set
//! as it opens: AppKit's window level and sharing type. macOS only, so far;
//! elsewhere the window opens as any other.

use gpui_kit::Window;

/// Gives `window` what its mod asked for as it opened.
pub(crate) fn apply(window: &Window, on_top: bool, private: bool) {
    if !(on_top || private) {
        return;
    }
    #[cfg(target_os = "macos")]
    macos::apply(window, on_top, private);
    #[cfg(not(target_os = "macos"))]
    let _ = window;
}

#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "reading a window's view from its handle; see SAFETY"
)]
mod macos {
    use {
        gpui_kit::Window,
        objc2::rc::Retained,
        objc2_app_kit::{NSFloatingWindowLevel, NSView, NSWindow, NSWindowSharingType},
        raw_window_handle::RawWindowHandle,
    };

    pub(super) fn apply(window: &Window, on_top: bool, private: bool) {
        let Some(native) = native(window) else {
            return;
        };
        if on_top {
            native.setLevel(NSFloatingWindowLevel);
            // Still there while another app is in front.
            native.setHidesOnDeactivate(false);
        }
        if private {
            native.setSharingType(NSWindowSharingType::None);
        }
    }

    /// The AppKit window of a GPUI window.
    fn native(window: &Window) -> Option<Retained<NSWindow>> {
        // Window has an inherent `window_handle` of its own.
        let handle = raw_window_handle::HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return None;
        };
        // SAFETY: the handle holds the window's live view, read on the main
        // thread, where this runs.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        view.window()
    }
}
