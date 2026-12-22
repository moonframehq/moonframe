// River holds pointer focus during an operation. Park the model's drag
// independently so ordinary clicks and data-device drags can cross the seam.
use super::{
    Connection, Dispatch, Layout, QueueHandle, Seat, Session,
    protocol::river_pointer_binding_v1::{self as binding, RiverPointerBindingV1 as Binding},
    seat,
};

const BTN_MIDDLE: u32 = 0x112;
const SIDEWAYS: i32 = 96;

#[derive(Default)]
pub(super) struct Pull {
    bindings: Vec<(Seat, Binding, bool)>,
    pending: Option<Seat>,
    active: Option<Seat>,
    origin: i32,
    delta: (i32, i32),
    released: bool,
    interrupted: bool,
}

impl Pull {
    pub(super) fn bind(&mut self, seat: &Seat, qh: &QueueHandle<Session>) {
        let binding = seat.get_pointer_binding(BTN_MIDDLE, seat::Modifiers::empty(), qh, ());
        self.bindings.push((seat.clone(), binding, false));
    }

    pub(super) fn remove(&mut self, seat: &Seat) {
        self.bindings.retain(|(owner, binding, _)| {
            if owner == seat {
                binding.destroy();
                false
            } else {
                true
            }
        });
        if self.pending.as_ref() == Some(seat) {
            self.pending = None;
        }
        if self.active.as_ref() == Some(seat) {
            self.active = None;
            self.interrupted = true;
        }
    }

    pub(super) fn input(&mut self, seat: &Seat, event: seat::Event) {
        if self.active.as_ref() == Some(seat) {
            match event {
                seat::Event::OpDelta { dx, dy } => self.delta = (dx, dy),
                seat::Event::OpRelease => self.released = true,
                _ => {},
            }
        }
    }

    pub(super) fn cancel(&mut self, layout: &mut Layout) {
        self.pending = None;
        if let Some(seat) = self.active.take() {
            seat.op_end();
        }
        layout.cancel_drag();
    }

    // Leave middle paste alone when there is no other screen.
    pub(super) fn enable(&mut self, available: bool) {
        for (_, binding, enabled) in &mut self.bindings {
            if *enabled != available {
                if available {
                    binding.enable();
                } else {
                    binding.disable();
                }
                *enabled = available;
            }
        }
    }

    // Requests that alter the operation belong in manage_start only.
    pub(super) fn manage(&mut self, layout: &mut Layout) -> bool {
        if std::mem::take(&mut self.interrupted) {
            self.cancel(layout);
            return true;
        }
        if let Some(seat) = self.pending.take()
            && self.active.is_none()
            && (layout.dragging() || layout.begin_drag(0))
        {
            self.origin = layout.offset_y();
            self.delta = (0, 0);
            self.released = false;
            seat.op_start_pointer();
            self.active = Some(seat);
            println!("pull start offset={}", self.origin);
        }
        let Some(seat) = self.active.as_ref() else {
            return false;
        };
        let (dx, dy) = self.delta;
        let changed = layout.drag_to(self.origin.saturating_add(dy));
        if self.released {
            seat.op_end();
            self.active = None;
            finish(layout, dx);
            println!(
                "pull end offset={} front={:?}",
                layout.offset_y(),
                layout.front()
            );
            return true;
        }
        changed
    }
}

fn finish(layout: &mut Layout, dx: i32) {
    if dx <= -SIDEWAYS {
        layout.cancel_drag();
    } else if dx < SIDEWAYS || !(1..layout.output().height).contains(&layout.offset_y()) {
        layout.release_drag();
    }
}

impl Dispatch<Binding, ()> for Session {
    fn event(
        s: &mut Self,
        binding: &Binding,
        event: binding::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, binding::Event::Pressed)
            && s.pull.active.is_none()
            && let Some((seat, _, _)) = s.pull.bindings.iter().find(|(_, b, _)| b == binding)
        {
            s.pull.pending = Some(seat.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meridian_layout::{Rect, ScreenId};

    #[test]
    fn park_reverse_cancel_and_promote() {
        let mut layout = Layout::new(Rect::new(80, -10, 640, 360));
        layout.add_screen(ScreenId(1));
        layout.add_screen(ScreenId(2));
        layout.begin_drag(0);
        layout.drag_to(240);
        finish(&mut layout, SIDEWAYS);
        assert_eq!(layout.offset_y(), 240);
        layout.drag_to(layout.offset_y() - 30);
        finish(&mut layout, -SIDEWAYS);
        assert_eq!(layout.front(), Some(ScreenId(1)));
        assert!(!layout.dragging());
        for (offset, expected) in [(179, 1), (180, 2)] {
            layout.begin_drag(0);
            layout.drag_to(offset);
            finish(&mut layout, 0);
            assert_eq!(layout.front(), Some(ScreenId(expected)));
            assert!(!layout.dragging());
        }
    }
}
