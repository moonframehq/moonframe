//! A mod's window kept above every app (`app:window` with `on_top`), made
//! part of the desktop (`desktop`) or left out of screen captures,
//! recordings and screen sharing (`private`), set as it opens: AppKit's
//! window level, collection behavior and sharing type. macOS only, so far;
//! elsewhere the window opens as any other.

#[cfg(target_os = "macos")]
mod through;

use {
    gpui_kit::{App, Window, WindowId},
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
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
    pub(crate) fn new(window: &Window, cx: &App) -> Self {
        let id = window.window_handle().window_id();
        crate::render::solid::note(id);
        Self {
            id,
            #[cfg(target_os = "macos")]
            through: macos::native(window)
                .map(|native| through::Through::watch(native, window.window_handle(), cx)),
        }
    }

    /// The window was laid out anew, or moved.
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

/// Makes `window`, on the desktop, at least `size`. It keeps the corner of
/// the screen it is nearest to, so that one at the bottom right grows up and
/// to the left rather than off the screen.
#[cfg_attr(
    not(target_os = "macos"),
    allow(unused_variables, clippy::needless_pass_by_ref_mut)
)]
pub(crate) fn grow_on_desktop(window: &mut Window, size: (f32, f32), cx: &mut App) {
    #[cfg(target_os = "macos")]
    macos::grow(window, size, cx);
}

/// Where a side of a window from `start` and `length` long goes as it
/// becomes `wanted` long, on a screen's from `screen.0` and `screen.1` long:
/// its new start and length. It keeps the end nearest the screen's, as far as
/// it then fits on the screen, and never shrinks. One already long enough
/// stays where it is, even partly off the screen.
#[cfg(any(target_os = "macos", test))]
fn grown(start: f64, length: f64, wanted: f64, screen: (f64, f64)) -> (f64, f64) {
    let longer = wanted.min(screen.1);
    if longer <= length {
        return (start, length);
    }
    let end = start + length;
    let screen_end = screen.0 + screen.1;
    let kept = if screen_end - end < start - screen.0 {
        end - longer
    } else {
        start
    };
    (kept.clamp(screen.0, screen_end - longer), longer)
}

/// Brings `window` over the app's others, and leaves the keyboard where the
/// user types. Elsewhere than on macOS a window in front has it.
#[cfg(any(feature = "acp", feature = "chat"))]
pub(crate) fn raise(window: &Window) {
    #[cfg(target_os = "macos")]
    if let Some(native) = macos::native(window) {
        native.orderFront(None);
    }
    #[cfg(not(target_os = "macos"))]
    window.activate_window();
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
        gpui_kit::{App, Window},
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
        // Nor does the desktop go as the app is hidden (⌘H, Hide Others).
        native.setCanHide(false);
        if let Some(panel) = native.downcast_ref::<NSPanel>() {
            // A click on it leaves the keyboard in the app in front.
            panel.setBecomesKeyOnlyIfNeeded(true);
        }
    }

    pub(super) fn grow(window: &Window, size: (f32, f32), cx: &mut App) {
        let Some(native) = native(window) else {
            return;
        };
        // Its new size is told to GPUI at once, which is busy until this
        // update returns.
        cx.spawn(async move |_| {
            let Some(screen) = native.screen() else {
                return;
            };
            let (now, visible) = (native.frame(), screen.visibleFrame());
            let (x, width) = super::grown(
                now.origin.x,
                now.size.width,
                f64::from(size.0),
                (visible.origin.x, visible.size.width),
            );
            let (y, height) = super::grown(
                now.origin.y,
                now.size.height,
                f64::from(size.1),
                (visible.origin.y, visible.size.height),
            );
            let mut frame = now;
            (frame.origin.x, frame.origin.y) = (x, y);
            (frame.size.width, frame.size.height) = (width, height);
            native.setFrame_display(frame, true);
        })
        .detach();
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

#[cfg(test)]
mod tests {
    use super::grown;

    #[test]
    fn a_window_on_the_desktop_grows_away_from_its_corner() {
        let screen = (100., 1000.);
        // Near the start of the screen, then near its end.
        assert_eq!(grown(108., 200., 300., screen), (108., 300.));
        assert_eq!(grown(892., 200., 300., screen), (792., 300.));
        // Dragged to where neither end leaves it room, it moves over.
        assert_eq!(grown(600., 200., 900., screen), (100., 900.));
        assert_eq!(grown(300., 200., 900., screen), (200., 900.));
        // What is larger stays, also partly off the screen, and none
        // outgrows it.
        assert_eq!(grown(20., 200., 200., screen), (20., 200.));
        assert_eq!(grown(20., 200., 300., screen), (100., 300.));
        assert_eq!(grown(892., 200., 150., screen), (892., 200.));
        assert_eq!(grown(900., 200., 5000., screen), (100., 1000.));
    }
}
