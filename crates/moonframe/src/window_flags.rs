//! A mod's window kept above every app (`app:window` with `on_top`), made
//! part of the desktop (`desktop`) or left out of screen captures,
//! recordings and screen sharing (`private`), set as it opens: AppKit's
//! window level, collection behavior and sharing type. macOS only, so far;
//! elsewhere the window opens as any other.

#[cfg(target_os = "macos")]
mod through;

use {
    gpui_kit::{Window, WindowId},
    moonframe_core::WindowPlace,
};

/// A window on the desktop, until dropped: clicks beside what it draws go
/// to the desktop under it.
pub(crate) struct OnDesktop {
    id: WindowId,
    #[cfg(target_os = "macos")]
    through: Option<through::Through>,
}

impl OnDesktop {
    /// Before the window first draws.
    pub(crate) fn new(window: &Window) -> Self {
        let id = window.window_handle().window_id();
        crate::render::solid::note(id);
        Self {
            id,
            #[cfg(target_os = "macos")]
            through: macos::native(window).map(|native| through::Through::watch(native, id)),
        }
    }

    /// The window was laid out anew.
    pub(crate) fn drawn(&self) {
        #[cfg(target_os = "macos")]
        if let Some(through) = &self.through {
            through.drawn();
        }
    }
}

impl Drop for OnDesktop {
    fn drop(&mut self) {
        crate::render::solid::forget(self.id);
    }
}

/// Whether this system puts a window with `place` on the desktop, so it opens
/// with no title bar or background.
pub(crate) fn on_desktop(place: &WindowPlace) -> bool {
    cfg!(target_os = "macos") && place.desktop
}

/// Gives `window` what its mod asked for as it opened.
pub(crate) fn apply(window: &Window, place: &WindowPlace) {
    if !(place.on_top || place.desktop || place.private) {
        return;
    }
    #[cfg(target_os = "macos")]
    macos::apply(window, place);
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
        moonframe_core::WindowPlace,
        objc2::rc::Retained,
        objc2_app_kit::{
            NSFloatingWindowLevel, NSPanel, NSView, NSWindow, NSWindowCollectionBehavior,
            NSWindowLevel, NSWindowSharingType,
        },
        raw_window_handle::RawWindowHandle,
    };

    /// `kCGBackstopMenuLevel`: under every app's windows, over the wallpaper
    /// and the Finder's icons, so that it gets its clicks.
    const DESKTOP: NSWindowLevel = -20;

    pub(super) fn apply(window: &Window, place: &WindowPlace) {
        let Some(native) = native(window) else {
            return;
        };
        if place.desktop {
            to_desktop(&native);
        }
        if place.on_top {
            native.setLevel(NSFloatingWindowLevel);
            // Still there while another app is in front.
            native.setHidesOnDeactivate(false);
        }
        if place.private {
            native.setSharingType(NSWindowSharingType::None);
        }
    }

    /// Under every window, on every Space, left where it is by Mission
    /// Control and Show Desktop, and out of the window cycle.
    fn to_desktop(native: &NSWindow) {
        native.setLevel(DESKTOP);
        native.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        // Its layout draws what shadow it wants; the window's would outline
        // the empty parts too.
        native.setHasShadow(false);
        // A panel's default is to go with its app.
        native.setHidesOnDeactivate(false);
        if let Some(panel) = native.downcast_ref::<NSPanel>() {
            // A click on it leaves the keyboard in the app in front.
            panel.setBecomesKeyOnlyIfNeeded(true);
        }
    }

    /// The AppKit window of a GPUI window.
    pub(super) fn native(window: &Window) -> Option<Retained<NSWindow>> {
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
