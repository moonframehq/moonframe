//! A captured press or a keyboard pickup. No shelf item or grant until drop.
use {
    super::{ART, Data, Desk, Error, Point, Rect, SOUND, TAB, WindowId, int, number, sound},
    moonframe_desktop::TransportCommand,
};

#[derive(Clone, Copy, PartialEq)]
enum Target {
    // keep-sorted start
    Pin,
    Play,
    // keep-sorted end
}

#[derive(Clone, Copy)]
pub(super) struct Carry {
    track: usize,
    origin: Option<Point>,
    hover: Option<Target>,
    pin: Rect,
    play: Rect,
}

impl Carry {
    pub(super) fn keyboard(self) -> bool {
        self.origin.is_none()
    }

    fn hit(&self, p: Point) -> Option<Target> {
        if self.pin.contains(p) {
            Some(Target::Pin)
        } else if self.play.contains(p) {
            Some(Target::Play)
        } else {
            None
        }
    }

    pub(super) fn snapshot(self) -> Data {
        Data::map([
            ("name", sound::NAMES[self.track].into()),
            ("x", int(self.pin.x)),
            ("y", int(self.pin.y)),
            ("width", int(self.pin.width)),
            ("height", int(self.pin.height)),
            ("playX", int(self.play.x)),
            ("keyboard", self.origin.is_none().into()),
            ("overPin", (self.hover == Some(Target::Pin)).into()),
            ("overPlay", (self.hover == Some(Target::Play)).into()),
        ])
    }
}

impl Desk {
    fn pickup(&self, m: &Data, pointer: bool) -> Option<Carry> {
        if pointer && number(m, "clip") != self.sound.track() as i32 + 1 {
            return None;
        }
        if self.pulling || self.moving.is_some() || !self.menu.is_empty() {
            return None;
        }
        let source = self
            .layout
            .visible_windows(SOUND)
            .find(|w| w.id == WindowId(5))?;
        let art = self.layout.visible_screens().find(|s| s.id == ART)?.clip;
        if art.height < 148 || art.width < 420 {
            return None;
        }
        let origin = if pointer {
            // Clips' first row fills the body inside its one-pixel border.
            let offset = |axis, size| {
                let fraction = m.get(axis)?.as_f64()?;
                let extent = number(m, size);
                (extent > 0 && (0.0..=1.0).contains(&fraction))
                    .then(|| (fraction * extent as f64).floor() as i32)
            };
            let p = Point::new(
                source.rect.x + 1 + offset("x", "width")?,
                source.rect.y + TAB + 1 + offset("y", "height")?,
            );
            if self.layout.hit_test(p)?.window != Some(WindowId(5)) {
                return None;
            }
            Some(p)
        } else {
            None
        };
        let x = (art.width - 396) / 2;
        let y = art.y + 54;
        Some(Carry {
            track: self.sound.track(),
            origin,
            hover: None,
            pin: Rect::new(x, y, 192, 64),
            play: Rect::new(x + 204, y, 192, 64),
        })
    }

    pub(super) fn pickup_key(&mut self) {
        self.carry = self.pickup(&Data::Nil, false);
    }

    pub(super) fn retire(&mut self) {
        self.carry = None;
        self.ticket = self.ticket.wrapping_add(1);
    }

    pub(super) fn transfer(&mut self, op: &str, m: &Data) -> bool {
        if self.studio().is_empty()
            || m.get("studio").and_then(Data::as_str) != Some(self.studio())
            || m.get("ticket").and_then(Data::as_f64) != Some(self.ticket as f64)
        {
            return false;
        }
        let pointer = op == "drag-clip";
        if pointer && m.get("button").and_then(Data::as_str) != Some("left") {
            return false;
        }
        let phase = m.get("phase").and_then(Data::as_str);
        if op == "pickup" || (pointer && phase == Some("down")) {
            if self.carry.is_some() {
                return false;
            }
            let Some(carry) = self.pickup(m, pointer) else {
                return false;
            };
            self.notice = "";
            self.carry = Some(carry);
            return true;
        }
        let Some(carry) = self.carry.as_mut() else {
            return false;
        };
        let target = match (carry.origin, op, phase) {
            (Some(p), "drag-clip", Some(phase @ ("move" | "up"))) => {
                let dest = Point::new(p.x + number(m, "dx"), p.y + number(m, "dy"));
                let hover = carry.hit(dest);
                if phase == "move" {
                    return std::mem::replace(&mut carry.hover, hover) != hover;
                }
                hover
            },
            (None, "drop-pin", _) => Some(Target::Pin),
            (None, "drop-play", _) => Some(Target::Play),
            _ => return false,
        };
        let track = carry.track;
        self.retire();
        if let Some(target) = target
            && self.deliver(track, target).is_err()
        {
            self.notice = "Recording unavailable";
        }
        true
    }

    fn deliver(&mut self, track: usize, target: Target) -> Result<(), Error> {
        let tray = self.tray.as_ref().ok_or(Error::Unavailable)?;
        if self.sound.track() != track {
            return Err(Error::Stale);
        }
        let connection = if self.controls.is_none() {
            Some(tray.connect()?)
        } else {
            None
        };
        tray.transfer(track, &mut self.sound)?;
        if let Some(view) = connection {
            self.controls = Some(view);
        }
        self.pin(true)?;
        if target == Target::Play {
            self.sound.transport(TransportCommand::Resume);
        }
        Ok(())
    }
}
