//! Where a growing window goes: moved up and left as far as it takes to stay
//! on its screen, clear of the menu bar and the Dock. macOS only, so far;
//! elsewhere it keeps its top left corner.

use gpui_kit::{App, Window};

/// How far to move (right, down) a span at `start` that is about to
/// be `next` long, so it ends within `low..high`; never past `low`.
#[cfg(any(target_os = "macos", test))]
fn moved(start: f32, next: f32, (low, high): (f32, f32)) -> f32 {
    (high - (start + next)).min(0.0).max((low - start).min(0.0))
}

/// A window's top left corner before it grows and after, measured right and
/// down.
#[derive(Clone, Copy, Debug)]
pub(super) struct Move {
    pub(super) from: (f32, f32),
    pub(super) to: (f32, f32),
}

/// Where `window` goes as it becomes `to` in size; None when it stays.
pub(super) fn moves(window: &Window, to: (f32, f32)) -> Option<Move> {
    #[cfg(target_os = "macos")]
    {
        let (left, top, screen) = macos::frames(window)?;
        let by = (
            moved(left, to.0, (screen.0, screen.2)),
            moved(top, to.1, (screen.1, screen.3)),
        );
        (by != (0.0, 0.0)).then_some(Move {
            from: (left, top),
            to: (left + by.0, top + by.1),
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, to);
        None
    }
}

/// Puts `window`'s top left corner at `corner`, once the caller is done with
/// it: AppKit calls back into the window as it moves.
pub(super) fn put(window: &Window, corner: (f32, f32), cx: &App) {
    #[cfg(target_os = "macos")]
    macos::put(window, corner, cx);
    #[cfg(not(target_os = "macos"))]
    let _ = (window, corner, cx);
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
        objc2_foundation::NSPoint,
        raw_window_handle::RawWindowHandle,
    };

    /// The window's left and top, and what its screen has free (left, top,
    /// right, bottom), measured down from AppKit's origin.
    pub(super) fn frames(window: &Window) -> Option<(f32, f32, (f32, f32, f32, f32))> {
        let native = native(window)?;
        let frame = native.frame();
        let screen = native.screen()?.visibleFrame();
        Some((
            frame.origin.x as f32,
            -(frame.origin.y + frame.size.height) as f32,
            (
                screen.origin.x as f32,
                -(screen.origin.y + screen.size.height) as f32,
                (screen.origin.x + screen.size.width) as f32,
                -screen.origin.y as f32,
            ),
        ))
    }

    pub(super) fn put(window: &Window, (left, top): (f32, f32), cx: &App) {
        let Some(native) = native(window) else {
            return;
        };
        cx.spawn(async move |_| {
            native.setFrameTopLeftPoint(NSPoint::new(f64::from(left), -f64::from(top)));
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
    fn it_moves_only_as_far_as_the_screen_asks() {
        let screen = (0.0, 1117.0);
        // Room below: it stays.
        assert_eq!(moved(200.0, 760.0, screen), 0.0);
        // It would end 133 past the edge.
        assert_eq!(moved(490.0, 760.0, screen), -133.0);
        // Larger than the screen: to its start, no further.
        assert_eq!(moved(490.0, 1400.0, screen), -490.0);
        // Already past the start: left there.
        assert_eq!(moved(-20.0, 1400.0, screen), 0.0);
        // A screen left of the main one.
        assert_eq!(moved(-700.0, 1180.0, (-1728.0, 0.0)), -480.0);
    }
}
