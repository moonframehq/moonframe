//! An app that stays open without a window (the shell's
//! `window = { stay_open = true }`), as Mac apps do: closing its last main
//! window hides it, with all that is in it, and a click on the Dock icon,
//! New Window, or a menu item of the shell brings it back. Quit still quits.
//!
//! macOS only: elsewhere nothing would be left to bring the window back
//! with, so closing it quits.

use {
    super::{MoonframeApp, hub},
    crate::actions::MenuSend,
    gpui_kit::{App, Context, Window, WindowId},
    std::cell::Cell,
};

thread_local! {
    /// The main window hidden in place of closing, or about to be once it
    /// has left full screen: emptied before then, it stays on screen.
    static HIDDEN: Cell<Option<WindowId>> = const { Cell::new(None) };
}

/// Whether closing a window hides it: only the last main one of an app that
/// asks to stay open.
fn hides(asked: bool, main: bool, main_windows: usize) -> bool {
    asked && main && main_windows <= 1
}

impl MoonframeApp {
    /// Hides `window` in place of closing it, if the app stays open without
    /// it. Returns whether it did; if not, the window is to close.
    pub(super) fn stays(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let stays = hides(
            self.chrome.stay_open && !crate::variants::running(),
            self.is_main(window),
            hub::every(cx).len(),
        ) && hide(window);
        if stays {
            // One closed while another app is in front changes nothing else
            // that would share `app.window.hidden`.
            cx.defer_in(window, |app, window, cx| app.sync_window(window, cx));
        }
        stays
    }
}

/// Whether `window` is the one hidden in place of closing.
pub(super) fn hidden(window: &Window) -> bool {
    HIDDEN.get() == Some(window.window_handle().window_id())
}

/// Brings back the window hidden in place of closing; false when none is.
pub(crate) fn show(cx: &mut App) -> bool {
    let Some(id) = HIDDEN.take() else {
        return false;
    };
    let hidden = cx
        .windows()
        .into_iter()
        .find(|window| window.window_id() == id);
    hidden.is_some_and(|hidden| {
        cx.activate(true);
        hidden
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    })
}

/// `window` is active: once on screen again, however it came back, it is no
/// longer the hidden one. One still leaving full screen to hide is active
/// too, and goes on.
pub(super) fn active(window: &Window) {
    if visible(window) && !leaving() {
        keep(window);
    }
}

/// `window` is asked for (a notification, a link): it is no longer hidden,
/// nor to be.
pub(super) fn keep(window: &Window) {
    if hidden(window) {
        HIDDEN.set(None);
    }
}

/// Keeps the shell's menu items working with the window hidden: each shows
/// it and runs there. Only for an app that stays open, as an action handled
/// app-wide is never greyed out in the menus.
pub(super) fn menu_actions(cx: &mut App) {
    cx.on_action(|action: &MenuSend, cx| {
        let Some(id) = HIDDEN.get() else {
            return;
        };
        let window = cx
            .windows()
            .into_iter()
            .find(|window| window.window_id() == id);
        if let (Some(window), Some(app)) = (window, hub::front(cx)) {
            let _ = window.update(cx, |_, window, cx| {
                app.update(cx, |app: &mut MoonframeApp, cx: &mut Context<_>| {
                    app.run_menu_item(&action.id, None, window, cx);
                });
            });
        }
        // After what the item put off: New Window shows this one itself.
        cx.defer(|cx| {
            show(cx);
        });
    });
}

#[cfg(target_os = "macos")]
use macos::{hide, leaving, visible};

#[cfg(not(target_os = "macos"))]
fn hide(_: &mut Window) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
fn leaving() -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
fn visible(_: &Window) -> bool {
    true
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "AppKit through objc2; see the SAFETY notes")]
mod macos {
    use {
        super::HIDDEN,
        block2::RcBlock,
        gpui_kit::Window,
        objc2::{
            rc::Retained,
            runtime::{NSObjectProtocol, ProtocolObject},
        },
        objc2_app_kit::{NSView, NSWindow, NSWindowDidExitFullScreenNotification},
        objc2_foundation::{NSNotification, NSNotificationCenter},
        raw_window_handle::RawWindowHandle,
        std::{cell::RefCell, ptr::NonNull},
    };

    thread_local! {
        /// What waits for the window to leave full screen.
        static LEAVING: RefCell<Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>> =
            const { RefCell::new(None) };
    }

    /// Takes `window` off the screen; false when it has no AppKit window.
    pub(super) fn hide(window: &mut Window) -> bool {
        let Some(native) = native(window) else {
            return false;
        };
        let id = window.window_handle().window_id();
        HIDDEN.set(Some(id));
        // Closed again on its way out of full screen: it hides once out.
        if leaving() {
            return true;
        }
        if !window.is_fullscreen() {
            native.orderOut(None);
            // Again, as AppKit tells the window it went from inside the call.
            HIDDEN.set(Some(id));
            return true;
        }
        // Ordered out in full screen, it would leave its Space there, black.
        let out = native.clone();
        let left = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(watch) = LEAVING.take() {
                // SAFETY: added to the default center below.
                unsafe { NSNotificationCenter::defaultCenter().removeObserver(watch.as_ref()) };
            }
            // Unless it was asked for again meanwhile.
            if HIDDEN.get() == Some(id) {
                out.orderOut(None);
                HIDDEN.set(Some(id));
            }
        });
        // SAFETY: AppKit's own notification name; the block runs on the main
        // thread, where AppKit posts it, and keeps no borrow across a call.
        let watch = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidExitFullScreenNotification),
                Some(&native),
                None,
                &left,
            )
        };
        LEAVING.set(Some(watch));
        window.toggle_fullscreen();
        true
    }

    /// Whether the window is on its way out of full screen, to hide.
    pub(super) fn leaving() -> bool {
        LEAVING.with_borrow(Option::is_some)
    }

    pub(super) fn visible(window: &Window) -> bool {
        native(window).is_none_or(|window| window.isVisible())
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

#[cfg(test)]
mod tests {
    use super::hides;

    #[test]
    fn only_the_last_main_window_of_an_app_that_asks_hides() {
        assert!(hides(true, true, 1));
        // Another main window is left, a mod's own window, an app that
        // quits with its window.
        assert!(!hides(true, true, 2));
        assert!(!hides(true, false, 1));
        assert!(!hides(false, true, 1));
    }
}
