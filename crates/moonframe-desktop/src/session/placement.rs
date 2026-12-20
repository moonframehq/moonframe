//! Fit session windows without depending on a renderer or activating a view.
use {
    super::{Frame, Placement, real},
    crate::ObjectId,
};

/// Current display bounds and usable work area, both in desktop logical
/// pixels. Pass the primary display first. Use stable, unique display IDs.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionDisplay {
    pub id: ObjectId,
    pub bounds: Frame,
    pub work_area: Frame,
}

impl SessionDisplay {
    fn valid(&self) -> bool {
        let b = self.bounds;
        let w = self.work_area;
        real(&b)
            && real(&w)
            && w.x >= b.x
            && w.y >= b.y
            && w.x + w.width <= b.x + b.width
            && w.y + w.height <= b.y + b.height
            && (b.x + b.width).is_finite()
            && (b.y + b.height).is_finite()
    }
}

impl Placement {
    /// Prefer the original display, then greatest overlap on the desktop,
    /// then the first usable display. As in the native window file, frames
    /// are screen-relative on macOS and desktop-relative elsewhere. Keep the
    /// window state as a hint only. Never activate a window to apply it.
    pub fn fit(&self, displays: &[SessionDisplay]) -> Option<Self> {
        if !real(&self.frame) || !self.screen.as_ref().is_none_or(real) {
            return None;
        }
        let local = cfg!(target_os = "macos");
        let desktop = if local {
            self.screen
                .map(|screen| offset(self.frame, screen.x, screen.y))
        } else {
            Some(self.frame)
        };
        let usable = displays.iter().filter(|d| d.valid());
        let own = usable
            .clone()
            .find(|d| self.display.as_ref() == Some(&d.id));
        let display = own.or_else(|| {
            // Keep the first (primary) on equal overlap, including zero.
            usable.rev().max_by(|a, b| {
                let area = |d: &SessionDisplay| desktop.map_or(0., |f| overlap(f, d.bounds));
                area(a).total_cmp(&area(b))
            })
        })?;
        let b = display.bounds;
        let mut frame = match (local, own, self.screen) {
            // Keep the offset of a window on a display that moved.
            (false, Some(_), Some(old)) => offset(self.frame, b.x - old.x, b.y - old.y),
            (true, None, _) => desktop.map_or(self.frame, |f| offset(f, -b.x, -b.y)),
            _ => self.frame,
        };
        let mut work = display.work_area;
        if local {
            work = offset(work, -display.bounds.x, -display.bounds.y);
        }
        if !real(&frame) || !real(&work) {
            return None;
        }
        frame.width = frame.width.min(work.width);
        frame.height = frame.height.min(work.height);
        frame.x = frame.x.clamp(work.x, work.x + (work.width - frame.width));
        frame.y = frame.y.clamp(work.y, work.y + (work.height - frame.height));
        Some(Self {
            view: self.view.clone(),
            state: self.state,
            frame,
            display: Some(display.id.clone()),
            screen: Some(display.bounds),
        })
    }
}

fn offset(frame: Frame, x: f32, y: f32) -> Frame {
    Frame {
        x: frame.x + x,
        y: frame.y + y,
        ..frame
    }
}

fn overlap(a: Frame, b: Frame) -> f64 {
    let along = |x: f32, w: f32, y: f32, h: f32| {
        ((f64::from(x) + f64::from(w)).min(f64::from(y) + f64::from(h)) - f64::from(x.max(y)))
            .max(0.)
    };
    along(a.x, a.width, b.x, b.width) * along(a.y, a.height, b.y, b.height)
}
