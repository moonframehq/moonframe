//! Clicks where a window on the desktop draws nothing, handed to what is
//! under it. macOS lets them through a window's clear parts by itself, but
//! not where a Metal layer covers it, as GPUI's does: so the window ignores
//! the mouse, except while the pointer is over something it drew. It hears
//! the pointer move from AppKit, which needs no permission for that, and
//! draws nothing for it. A click it ignores is still told to the rows and
//! columns that wait for one outside them (`outside`).
#![allow(
    unsafe_code,
    reason = "event monitors take and return raw events; see SAFETY"
)]

use {
    block2::RcBlock,
    gpui_kit::{AnyWindowHandle, App, AsyncApp, Pixels, Point, point, px},
    objc2::{rc::Retained, runtime::AnyObject},
    objc2_app_kit::{NSEvent, NSEventMask, NSEventType, NSWindow},
    std::{cell::Cell, ptr::NonNull, rc::Rc},
};

/// Watches the pointer for one window, until dropped.
pub(crate) struct Through {
    pointer: Rc<Pointer>,
    monitors: Vec<Retained<AnyObject>>,
}

struct Pointer {
    native: Retained<NSWindow>,
    window: AnyWindowHandle,
    cx: AsyncApp,
    /// Whether it was over something drawn when last looked at.
    over: Cell<bool>,
    /// The press under way began in this window.
    held: Cell<bool>,
    /// Where a press the window ignored began, over its empty part.
    beside: Cell<Option<Point<Pixels>>>,
}

impl Pointer {
    /// Has the window take the mouse where it drew something at the pointer,
    /// and ignore it elsewhere.
    fn look(&self) {
        self.look_past(0);
    }

    /// The same, as `event` says the pointer moved, or a button went down
    /// or up; `here` when it came to this app rather than another.
    fn hear(&self, event: &NSEvent, here: bool) {
        let kind = event.r#type();
        let own = here && event.windowNumber() == self.native.windowNumber();
        if matches!(
            kind,
            NSEventType::LeftMouseDown | NSEventType::RightMouseDown
        ) {
            self.held.set(own);
            self.beside.set(None);
        }
        // GPUI tells of those this window gets itself.
        if !own {
            self.hear_click(kind);
        }
        let released = match kind {
            NSEventType::LeftMouseUp => 1,
            NSEventType::RightMouseUp => 1 << 1,
            _ => 0,
        };
        self.look_past(released);
    }

    /// Tells what waits for a click outside it of one that another window,
    /// this app's or another's, got where this one is empty.
    fn hear_click(&self, kind: NSEventType) {
        if kind == NSEventType::LeftMouseDown {
            self.beside.set(self.at().filter(|at| !self.drew(*at)));
        }
        if kind != NSEventType::LeftMouseUp {
            return;
        }
        let Some((down, up)) = self.beside.take().zip(self.at()) else {
            return;
        };
        let outsides = crate::render::solid::outsides(self.window.window_id(), down, up);
        if outsides.is_empty() {
            return;
        }
        // Once AppKit is done with the event: GPUI may be busy now.
        let window = self.window;
        self.cx
            .spawn(async move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    for send in outsides {
                        send(window, cx);
                    }
                });
            })
            .detach();
    }

    /// Where the pointer is in the window, if it is.
    fn at(&self) -> Option<Point<Pixels>> {
        let (at, frame) = (NSEvent::mouseLocation(), self.native.frame());
        // The screen's y goes up, the window's down.
        let x = at.x - frame.origin.x;
        let y = frame.origin.y + frame.size.height - at.y;
        if x < 0. || y < 0. || x >= frame.size.width || y >= frame.size.height {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
        Some(point(px(x as f32), px(y as f32)))
    }

    fn drew(&self, at: Point<Pixels>) -> bool {
        crate::render::solid::is_at(self.window.window_id(), at)
    }

    /// What [`Self::look`] does, the buttons in the bits of `released` being
    /// up, whatever AppKit still says of them.
    fn look_past(&self, released: usize) {
        // A press keeps going where it began: a window dragged trails the
        // pointer, which may be off it for a moment. One that began
        // elsewhere may bring a file to drop here.
        if NSEvent::pressedMouseButtons() & !released == 0 {
            self.held.set(false);
        }
        if self.held.get() {
            return;
        }
        let over = self.at().is_some_and(|at| self.drew(at));
        if self.over.replace(over) != over {
            self.native.setIgnoresMouseEvents(!over);
        }
    }
}

impl Through {
    pub(super) fn watch(native: Retained<NSWindow>, window: AnyWindowHandle, cx: &App) -> Self {
        native.setIgnoresMouseEvents(true);
        let pointer = Rc::new(Pointer {
            native,
            window,
            cx: cx.to_async(),
            over: Cell::new(false),
            held: Cell::new(false),
            beside: Cell::new(None),
        });
        // What the press did may have changed what is under the pointer, such
        // as a menu it closed: the button is heard coming up too.
        let heard = NSEventMask::MouseMoved
            | NSEventMask::LeftMouseDragged
            | NSEventMask::LeftMouseDown
            | NSEventMask::LeftMouseUp
            | NSEventMask::RightMouseDown
            | NSEventMask::RightMouseUp;
        // Events over other apps come to the one, those over this app to the
        // other.
        let elsewhere = RcBlock::new({
            let pointer = pointer.clone();
            move |event: NonNull<NSEvent>| {
                // SAFETY: AppKit passes a valid event that outlives this call.
                pointer.hear(unsafe { event.as_ref() }, false);
            }
        });
        let here = RcBlock::new({
            let pointer = pointer.clone();
            move |event: NonNull<NSEvent>| {
                // SAFETY: as above.
                pointer.hear(unsafe { event.as_ref() }, true);
                event.as_ptr()
            }
        });
        let monitors = [
            NSEvent::addGlobalMonitorForEventsMatchingMask_handler(heard, &elsewhere),
            // SAFETY: the handler always returns the event AppKit gave it,
            // which AppKit keeps alive.
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(heard, &here) },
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
