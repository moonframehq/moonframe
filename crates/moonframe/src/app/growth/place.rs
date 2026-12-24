//! Where a growing window goes: it keeps its center, moved as far as it takes
//! to stay on its screen, clear of the menu bar and the Dock. macOS only, so
//! far; elsewhere it keeps its top left corner.

use gpui_kit::{App, Window};

/// How far to move (right, down) a span at `start` that is `now` long and
/// about to be `next`, so its middle stays where it is and it ends within
/// `low..high`; never past `low`, unless it was already.
#[cfg(any(target_os = "macos", test))]
fn moved(start: f32, (now, next): (f32, f32), (low, high): (f32, f32)) -> f32 {
    let (low, high) = (low.min(start), high.max(start + now));
    let to = start + (now - next) / 2.0;
    to.min(high - next).max(low).round() - start
}

/// A window's top left corner before it grows and after, measured right and
/// down.
#[derive(Clone, Copy, Debug)]
pub(super) struct Move {
    pub(super) from: (f32, f32),
    pub(super) to: (f32, f32),
}

/// Where `window` goes as its content becomes `to` in size, from `from`; None
/// when it stays.
pub(super) fn moves(window: &Window, from: (f32, f32), to: (f32, f32)) -> Option<Move> {
    #[cfg(target_os = "macos")]
    {
        let macos::Frames {
            corner: (left, top),
            size: (width, height),
            screen,
        } = macos::frames(window)?;
        // The frame may have a title bar over the content.
        let next = (width + to.0 - from.0, height + to.1 - from.1);
        let by = (
            moved(left, (width, next.0), (screen.0, screen.2)),
            moved(top, (height, next.1), (screen.1, screen.3)),
        );
        (by != (0.0, 0.0)).then_some(Move {
            from: (left, top),
            to: (left + by.0, top + by.1),
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, from, to);
        None
    }
}

/// Puts `window`'s top left corner at `corner` with its content `size` large,
/// both at once, so no edge is drawn out of step. It happens once the caller
/// is done with the window: AppKit calls back into it as it changes.
pub(super) fn put(window: &Window, corner: (f32, f32), size: (f32, f32), cx: &App) {
    #[cfg(target_os = "macos")]
    macos::put(window, corner, size, cx);
    #[cfg(not(target_os = "macos"))]
    let _ = (window, corner, size, cx);
}

#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "reading a window's view from its handle; see SAFETY"
)]
mod macos {
    use {
        gpui_kit::{App, Window},
        objc2::rc::Retained,
        objc2_app_kit::{NSView, NSWindow},
        objc2_foundation::{NSPoint, NSRect, NSSize},
        raw_window_handle::RawWindowHandle,
    };

    /// A window and its screen, measured right, and down from AppKit's origin.
    pub(super) struct Frames {
        /// The window's left and top.
        pub(super) corner: (f32, f32),
        /// Its width and height, title bar and all.
        pub(super) size: (f32, f32),
        /// What its screen has free: left, top, right, bottom.
        pub(super) screen: (f32, f32, f32, f32),
    }

    pub(super) fn frames(window: &Window) -> Option<Frames> {
        let native = native(window)?;
        let frame = native.frame();
        let screen = native.screen()?.visibleFrame();
        Some(Frames {
            corner: (
                frame.origin.x as f32,
                -(frame.origin.y + frame.size.height) as f32,
            ),
            size: (frame.size.width as f32, frame.size.height as f32),
            screen: (
                screen.origin.x as f32,
                -(screen.origin.y + screen.size.height) as f32,
                (screen.origin.x + screen.size.width) as f32,
                -screen.origin.y as f32,
            ),
        })
    }

    pub(super) fn put(window: &Window, corner: (f32, f32), size: (f32, f32), cx: &App) {
        let Some(native) = native(window) else {
            return;
        };
        cx.spawn(async move |_| {
            let content = NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(f64::from(size.0), f64::from(size.1)),
            );
            let size = native.frameRectForContentRect(content).size;
            let origin = NSPoint::new(f64::from(corner.0), -f64::from(corner.1) - size.height);
            native.setFrame_display(NSRect::new(origin, size), true);
        })
        .detach();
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
    use super::moved;

    #[test]
    fn it_grows_around_its_middle_as_far_as_the_screen_allows() {
        let screen = (0.0, 1117.0);
        // Room on both sides: as much above as below.
        assert_eq!(moved(300.0, (480.0, 760.0), screen), -140.0);
        // It would end past the edge: only as far down as fits.
        assert_eq!(moved(600.0, (480.0, 760.0), screen), -243.0);
        // Near the top: it stays on the screen.
        assert_eq!(moved(40.0, (480.0, 760.0), screen), -40.0);
        // Larger than the screen: to its start, no further.
        assert_eq!(moved(490.0, (480.0, 1400.0), screen), -490.0);
        // Already past the start: no further out.
        assert_eq!(moved(-20.0, (480.0, 1400.0), screen), 0.0);
        // Already past the end: no further out.
        assert_eq!(moved(900.0, (480.0, 500.0), screen), -20.0);
        // A screen left of the main one.
        assert_eq!(moved(-700.0, (680.0, 1180.0), (-1728.0, 0.0)), -480.0);
    }

    #[test]
    fn given_back_its_room_it_is_where_it_was() {
        let screen = (0.0, 1117.0);
        let grown = 300.0 + moved(300.0, (184.0, 760.0), screen);
        assert_eq!(grown + moved(grown, (760.0, 184.0), screen), 300.0);
    }
}
