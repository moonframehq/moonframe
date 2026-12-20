//! One GPUI window. The portable layout owns every hit, raise and drag.
#[path = "meridian/sound.rs"]
mod sound;
#[cfg(test)]
#[path = "meridian/tests.rs"]
mod tests;

use {
    meridian_layout::{Layout, Point, Rect, ScreenId, WindowId},
    moonframe::{Data, Handle, Moonframe, Native, moonframe_core::SHELL},
    std::{path::PathBuf, process::ExitCode},
};

fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/meridian")
}

fn main() -> ExitCode {
    Moonframe::new("meridian")
        .title("Meridian")
        .app_id("dev.moonframe.meridian")
        .app_dir(directory())
        .native("meridian", || {
            let mut desk = Desk::new();
            match std::env::var("MERIDIAN_START").as_deref() {
                Ok("studio") => desk.cycle(),
                Ok("split") => desk.peek(),
                _ => {},
            }
            desk
        })
        .run()
}

const ART: ScreenId = ScreenId(1);
const SOUND: ScreenId = ScreenId(2);
const BAR: i32 = 34;
const TAB: i32 = 30;

struct Desk {
    layout: Layout,
    moving: Option<(WindowId, Point)>,
    pulling: bool,
    sound: sound::Deck,
}

fn number(m: &Data, key: &str) -> i32 {
    m.get(key)
        .and_then(Data::as_f64)
        .unwrap_or_default()
        .round()
        .clamp(-65536., 65536.) as i32
}

fn int(n: i32) -> Data {
    i64::from(n).into()
}

impl Desk {
    fn new() -> Self {
        let mut layout = Layout::new(Rect::new(0, 0, 1180, 780));
        layout.add_screen(ART);
        layout.add_screen(SOUND);
        let mut desk = Self {
            layout,
            moving: None,
            pulling: false,
            sound: sound::Deck::default(),
        };
        desk.arrange();
        desk.layout.focus(WindowId(1));
        desk
    }

    // Initial composition and explicit Arrange. Resizing preserves moved origins.
    fn frames(&self) -> [(ScreenId, WindowId, Rect); 6] {
        let Rect { width, height, .. } = self.layout.output();
        let gap = (width / 44).clamp(12, 34);
        let top = BAR + gap;
        let h = (height - top - gap).max(460);
        let w = (width - gap * 3).max(670);
        let left = (w * 56 / 100).min(h + 68);
        let right = w - left;
        let x = left + gap * 2;
        let gallery = (h * 65 / 100).min(right * 4 / 5 + 96);
        let track = (h * 49 / 100).clamp(214, 360);
        let deck = w * 66 / 100;
        [
            (ART, WindowId(1), Rect::new(gap, top, left, h)),
            (ART, WindowId(2), Rect::new(x, top, right, gallery)),
            (
                ART,
                WindowId(3),
                Rect::new(x, top + gallery + gap, right, h - gallery - gap),
            ),
            (SOUND, WindowId(4), Rect::new(gap, top, deck, track)),
            (
                SOUND,
                WindowId(5),
                Rect::new(deck + gap * 2, top, w - deck, track),
            ),
            (
                SOUND,
                WindowId(6),
                Rect::new(gap, top + track + gap, w + gap, h - track - gap),
            ),
        ]
    }

    fn arrange(&mut self) {
        self.moving = None;
        for (screen, id, rect) in self.frames() {
            if self.layout.window_rect(id).is_some() {
                self.layout.set_window_rect(id, rect);
            } else {
                self.layout.add_window(screen, id, rect);
            }
        }
    }

    fn clamp(&self, rect: Rect, p: Point) -> Point {
        let out = self.layout.output();
        Point::new(
            p.x.clamp(0, (out.width - rect.width).max(0)),
            p.y.clamp(BAR, (out.height - TAB).max(BAR)),
        )
    }

    fn resize(&mut self, w: i32, h: i32) -> bool {
        if w < 1 || h < 1 {
            return false;
        }
        let split = self.layout.dragging() && !self.pulling;
        let old = self.frames();
        if !self.layout.resize_output(Rect::new(0, 0, w, h)) {
            return false;
        }
        self.pulling = false;
        self.moving = None;
        for ((_, id, mut rect), (_, _, base)) in self.frames().into_iter().zip(old) {
            if let Some(saved) = self.layout.window_rect(id).filter(|r| *r != base) {
                let p = self.clamp(rect, Point::new(saved.x, saved.y));
                rect.x = p.x;
                rect.y = p.y;
            }
            self.layout.set_window_rect(id, rect);
        }
        if split {
            self.peek();
        }
        true
    }

    fn cancel(&mut self) {
        self.pulling = false;
        self.moving = None;
        self.layout.cancel_drag();
    }

    fn cycle(&mut self) {
        self.cancel();
        self.layout.rotate_next();
        self.layout
            .focus(WindowId(if self.layout.front() == Some(ART) {
                1
            } else {
                4
            }));
    }

    // A latched M01 gesture gives the mouse back for working in both screens.
    fn peek(&mut self) {
        self.cancel();
        self.layout.begin_drag(0);
        self.layout.drag_to(self.layout.output().height * 47 / 100);
    }

    fn event(&mut self, m: &Data) -> bool {
        let action = m.get("action").and_then(Data::as_str);
        match action {
            Some("resize") => return self.resize(number(m, "width"), number(m, "height")),
            Some("cycle") => self.cycle(),
            Some("arrange") => self.arrange(),
            Some("cancel") => self.cancel(),
            Some("peek") if self.layout.dragging() => self.cancel(),
            Some("peek") => self.peek(),
            Some("focus") => return self.layout.focus(WindowId(number(m, "id") as u64)),
            Some("sound") => {
                self.layout.focus(WindowId(number(m, "id") as u64));
                self.sound.command(m);
            },
            Some("pointer") => return self.pointer(m),
            _ => return false,
        }
        true
    }

    fn pointer(&mut self, m: &Data) -> bool {
        if m.get("button").and_then(Data::as_str) != Some("left") {
            return false;
        }
        let dy = number(m, "dy");
        match m.get("phase").and_then(Data::as_str) {
            Some("down") => {
                self.moving = None;
                let coord = |origin, fraction, dimension| {
                    let ratio = m
                        .get(fraction)
                        .and_then(Data::as_f64)
                        .unwrap_or(0.)
                        .clamp(0., 1.);
                    number(m, origin) + (ratio * f64::from(number(m, dimension))).floor() as i32
                };
                let Some(hit) = self.layout.hit_test(Point::new(
                    coord("originX", "x", "width"),
                    coord("originY", "y", "height"),
                )) else {
                    return false;
                };
                if hit.screen_local.y < BAR && Some(hit.screen) == self.layout.front() {
                    // Re-grab a latched split without jumping at the new anchor.
                    let offset = self.layout.offset_y();
                    self.layout.cancel_drag();
                    self.layout.begin_drag(-offset);
                    self.layout.drag_to(0);
                    self.pulling = true;
                    return true;
                }
                let Some(id) = hit.window else {
                    return self.layout.clear_focus();
                };
                if hit.window_local.is_some_and(|p| p.y < TAB)
                    && let Some(r) = self.layout.window_rect(id)
                {
                    self.moving = Some((id, Point::new(r.x, r.y)));
                }
                self.layout.focus(id)
            },
            Some(phase @ ("move" | "up")) => {
                let up = phase == "up";
                if self.pulling {
                    let changed = self.layout.drag_to(dy);
                    if up {
                        self.pulling = false;
                        self.layout.release_drag();
                        return true;
                    }
                    return changed;
                }
                let Some((id, origin)) = self.moving else {
                    return false;
                };
                if up {
                    self.moving = None;
                }
                let Some(r) = self.layout.window_rect(id) else {
                    return false;
                };
                let mut p = self.clamp(r, Point::new(origin.x + number(m, "dx"), origin.y + dy));
                // Never lose a captured tab behind the other screen.
                if let Some(s) = self
                    .layout
                    .visible_screens()
                    .find(|s| self.layout.visible_windows(s.id).any(|w| w.id == id))
                {
                    p.y = p.y.min((s.clip.height - TAB).max(origin.y));
                }
                self.layout.move_window(id, p)
            },
            _ => false,
        }
    }

    fn snapshot(&self) -> Data {
        let l = &self.layout;
        let screens = l
            .visible_screens()
            .map(|s| {
                let windows = l
                    .visible_windows(s.id)
                    .map(|w| {
                        Data::map([
                            ("id", Data::Integer(w.id.0 as i64)),
                            ("focused", (l.focused() == Some(w.id)).into()),
                            ("x", int(w.local.x)),
                            ("y", int(w.local.y)),
                            ("width", int(w.local.width)),
                            ("height", int(w.local.height)),
                        ])
                    })
                    .collect();
                Data::map([
                    ("art", (s.id == ART).into()),
                    ("top", int(s.clip.y)),
                    ("height", int(s.clip.height)),
                    ("windows", Data::List(windows)),
                ])
            })
            .collect();
        Data::map([
            ("art", (l.front() == Some(ART)).into()),
            ("offset", int(l.offset_y())),
            ("screens", Data::List(screens)),
            ("width", int(l.output().width)),
            ("height", int(l.output().height)),
            ("bar", int(BAR)),
            ("tab", int(TAB)),
            ("split", l.dragging().into()),
            ("pulling", self.pulling.into()),
            ("sound", self.sound.snapshot()),
        ])
    }
}

impl Native for Desk {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        host.publish(self.snapshot());
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        self.sound.playing()
    }

    fn tick(&mut self, host: &Handle) {
        self.sound.poll();
        if self
            .layout
            .visible_windows(SOUND)
            .any(|w| w.id == WindowId(4) && w.clip.height > TAB)
        {
            host.publish(self.snapshot());
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, m: Data) {
        if from == SHELL && self.event(&m) {
            host.publish(self.snapshot());
        }
    }
}
