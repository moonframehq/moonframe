//! Clicks where a window on the desktop draws nothing, handed to what is
//! under it. macOS lets them through a window's clear parts by itself, but
//! not where a Metal layer covers it, as GPUI's does: so the window ignores
//! the mouse, except while the pointer is over something it drew. It hears
//! the pointer move from AppKit, which needs no permission for that, and
//! draws nothing for it.
#![allow(
    unsafe_code,
    reason = "event monitors take and return raw events; see SAFETY"
)]

use {
    block2::RcBlock,
    gpui_kit::{WindowId, point, px},
    objc2::{rc::Retained, runtime::AnyObject},
    objc2_app_kit::{NSEvent, NSEventMask, NSWindow},
    std::{cell::Cell, ptr::NonNull, rc::Rc},
};

/// Watches the pointer for one window, until dropped.
pub(crate) struct Through {
    pointer: Rc<Pointer>,
    monitors: Vec<Retained<AnyObject>>,
}

struct Pointer {
    native: Retained<NSWindow>,
    id: WindowId,
    /// Whether it was over something drawn when last looked at.
    over: Cell<bool>,
}

impl Pointer {
    /// Has the window take the mouse where it drew something at the pointer,
    /// and ignore it elsewhere.
    fn look(&self) {
        // A press keeps going where it began: a window dragged trails the
        // pointer, which may be off it for a moment.
        if NSEvent::pressedMouseButtons() != 0 {
            return;
        }
        let (at, frame) = (NSEvent::mouseLocation(), self.native.frame());
        // The screen's y goes up, the window's down.
        let x = at.x - frame.origin.x;
        let y = frame.origin.y + frame.size.height - at.y;
        #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
        let over = crate::render::solid::is_at(self.id, point(px(x as f32), px(y as f32)));
        if self.over.replace(over) != over {
            self.native.setIgnoresMouseEvents(!over);
        }
    }
}

impl Through {
    pub(super) fn watch(native: Retained<NSWindow>, id: WindowId) -> Self {
        native.setIgnoresMouseEvents(true);
        let pointer = Rc::new(Pointer {
            native,
            id,
            over: Cell::new(false),
        });
        // Moves over other apps come to the one, those over this app to the
        // other.
        let elsewhere = RcBlock::new({
            let pointer = pointer.clone();
            move |_: NonNull<NSEvent>| pointer.look()
        });
        let here = RcBlock::new({
            let pointer = pointer.clone();
            move |event: NonNull<NSEvent>| {
                pointer.look();
                event.as_ptr()
            }
        });
        let monitors = [
            NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
                NSEventMask::MouseMoved,
                &elsewhere,
            ),
            // SAFETY: the handler always returns the event AppKit gave it,
            // which AppKit keeps alive.
            unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    NSEventMask::MouseMoved,
                    &here,
                )
            },
        ];
        Self {
            pointer,
            monitors: monitors.into_iter().flatten().collect(),
        }
    }

    /// Looks again once the window drew something else under a pointer that
    /// stays where it is.
    pub(crate) fn drawn(&self) {
        self.pointer.look();
    }
}

impl Drop for Through {
    fn drop(&mut self) {
        for monitor in &self.monitors {
            // SAFETY: AppKit gave this monitor, and it is removed once.
            unsafe { NSEvent::removeMonitor(monitor) };
        }
    }
}
