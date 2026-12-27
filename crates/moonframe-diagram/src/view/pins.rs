//! Numbered pins on nodes, as threads about them have: each at the top right
//! of every node its thread is about, the same size at any zoom. One whose
//! nodes are all out of sight waits at the view's edge, on their side.
//!
//! The owner shows one thread's card over the view: it names the pin as the
//! open one and hears where its nodes are, once, then that they are on the
//! move, and where they came to rest. So no frame waits on the owner.

use {
    super::{DiagramEvent, DiagramView, paint, style::Palette},
    crate::{
        geometry::{Point, Rect, bounds},
        model::Tone,
    },
    gpui_kit::*,
    std::{collections::HashMap, time::Duration},
};

const RADIUS: f32 = 10.0;
/// From one pin's middle to the next one's on the same node.
const APART: f32 = 23.0;
/// How far a pin's middle stays from the view's edge.
const INSET: f32 = 16.0;
/// How long the view rests before its owner hears where the nodes are.
const REST: Duration = Duration::from_millis(150);

#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub id: String,
    /// What it says: a number.
    pub label: String,
    pub tone: Tone,
    /// The nodes it is about.
    pub about: Vec<String>,
}

/// Where the nodes of the open pin are, on screen, from the view's corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spots {
    pub rect: Rect,
    pub width: f32,
    pub height: f32,
}

/// The pin whose card its owner shows.
pub(crate) struct Opened {
    id: String,
    /// Which time the owner opened it: a new one is told anew.
    time: i64,
    /// Its nodes are brought into view first, once they are laid out.
    reveal: bool,
    /// What the owner was told last; none while they move.
    told: Option<Spots>,
    /// Where they are now, and the wait for them to rest there.
    now: Option<Spots>,
    resting: Option<Task<()>>,
}

/// One circle to draw: the pin's place in the list, and its middle.
pub(crate) type Placed = (usize, Point);

/// Where each pin goes in a view of `w` by `h`; `on_screen` says where a node
/// is.
pub(crate) fn places(
    pins: &[Pin],
    on_screen: impl Fn(&str) -> Option<Rect>,
    (w, h): (f32, f32),
) -> Vec<Placed> {
    let view = Rect::new(0.0, 0.0, w, h);
    let clamp = |at: Point| {
        let within = |v: f32, most: f32| v.min(most - INSET).max(INSET);
        Point::new(within(at.x, w), within(at.y, h))
    };
    let mut out: Vec<Placed> = Vec::new();
    let mut edge = Vec::new();
    let mut on_node: HashMap<&str, f32> = HashMap::new();
    for (index, pin) in pins.iter().enumerate() {
        let spots = pin.about.iter().filter_map(|id| Some((id, on_screen(id)?)));
        let (seen, unseen): (Vec<_>, Vec<_>) = spots.partition(|(_, r)| r.overlaps(&view));
        if seen.is_empty() {
            edge.extend(unseen.first().map(|(_, r)| (index, r.center())));
            continue;
        }
        for (id, r) in seen {
            let before = on_node.entry(id.as_str()).or_default();
            let at = Point::new(r.right() - 12.0 - *before * APART, r.y);
            *before += 1.0;
            // The corner of a node in sight may be out of it.
            if clamp(at) == at {
                out.push((index, at));
            } else {
                edge.push((index, at));
            }
        }
    }
    // Along the edge, each at the nearest place no other pin has.
    for (index, wanted) in edge {
        let at = clamp(wanted);
        let upright = at.x != wanted.x;
        let (long, deep) = if upright {
            (h, w)
        } else {
            (w, h)
        };
        // Away from the edge once that is full.
        let inward = if (if upright {
            at.x
        } else {
            at.y
        }) > deep / 2.0
        {
            -APART
        } else {
            APART
        };
        let steps = (long / APART).ceil() as i32;
        let rows = (deep / APART).ceil() as i32;
        let free = (0..rows)
            .flat_map(|row| (0..=steps * 2).map(move |n| (row, n)))
            .map(|(row, n)| {
                // 0, 1, -1, 2, -2 and so on.
                let along = ((n + 1) / 2
                    * if n % 2 == 0 {
                        -1
                    } else {
                        1
                    }) as f32
                    * APART;
                let into = row as f32 * inward;
                if upright {
                    Point::new(at.x + into, at.y + along)
                } else {
                    Point::new(at.x + along, at.y + into)
                }
            })
            .find(|p| clamp(*p) == *p && out.iter().all(|(_, q)| q.distance(*p) >= APART));
        out.push((index, free.unwrap_or(at)));
    }
    out
}

/// Near black or white, whichever reads better on `color`.
fn readable_on(color: Hsla) -> Hsla {
    let rgb = color.to_rgb();
    let linear = |part: f32| {
        if part <= 0.040_45 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    };
    let light = 0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b);
    if light > 0.2 {
        hsla(0.0, 0.0, 0.1, 1.0)
    } else {
        white()
    }
}

/// The pins, over all else, each edged in the background's color so that it
/// stands off a node of its own.
pub(crate) fn paint(
    pins: &[Pin],
    placed: &[Placed],
    open: Option<&str>,
    palette: Palette,
    origin: gpui_kit::Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let circle = |center: Point, radius: f32, color: Hsla, window: &mut Window| {
        let at = point(
            origin.x + px(center.x - radius),
            origin.y + px(center.y - radius),
        );
        let area = Bounds::new(at, size(px(radius * 2.0), px(radius * 2.0)));
        window.paint_quad(fill(area, color).corner_radii(px(radius)));
    };
    for (index, center) in placed {
        let pin = &pins[*index];
        let color = palette.tone(pin.tone, cx);
        if open == Some(pin.id.as_str()) {
            circle(*center, RADIUS + 3.5, color, window);
        }
        circle(*center, RADIUS + 1.5, palette.background, window);
        circle(*center, RADIUS, color, window);
        let text = readable_on(color);
        paint::small_text(&pin.label, *center, 11.0, text, origin, window, cx);
    }
}

impl DiagramView {
    /// The pins to draw, and the one whose card the owner shows over it, with
    /// which time it opened that.
    pub fn set_pins(
        &mut self,
        pins: Vec<Pin>,
        open: Option<(String, i64)>,
        cx: &mut Context<Self>,
    ) {
        let now = self.opened.as_ref().map(|one| (one.id.as_str(), one.time));
        if now != open.as_ref().map(|(id, time)| (id.as_str(), *time)) {
            self.opened = open.map(|(id, time)| Opened {
                id,
                time,
                reveal: true,
                told: None,
                now: None,
                resting: None,
            });
            cx.notify();
        }
        if pins != *self.pins {
            self.pins = pins.into();
            cx.notify();
        }
    }

    pub(crate) fn open_pin(&self) -> Option<&str> {
        self.opened.as_ref().map(|opened| opened.id.as_str())
    }

    /// A pin clicked: the owner opens or closes its thread, unless it is the
    /// open one waiting at the edge, whose nodes come back into view.
    pub(crate) fn press_pin(&mut self, id: String, cx: &mut Context<Self>) {
        let (width, height) = self.extent();
        let away = self
            .opened_rect()
            .is_some_and(|rect| !rect.overlaps(&self.camera.visible(width, height)));
        match self.opened.as_mut().filter(|one| one.id == id && away) {
            Some(opened) => opened.reveal = true,
            None => cx.emit(DiagramEvent::Pin(id)),
        }
    }

    /// The pin under `screen`, the topmost.
    pub(crate) fn pin_at(&self, rects: &HashMap<String, Rect>, screen: Point) -> Option<String> {
        if self.pins.is_empty() {
            return None;
        }
        let on_screen = |id: &str| Some(self.camera.rect_to_screen(*rects.get(id)?));
        let placed = places(&self.pins, on_screen, self.extent());
        let hit = placed
            .iter()
            .rev()
            .find(|(_, center)| center.distance(screen) <= RADIUS + 1.5)?;
        Some(self.pins[hit.0].id.clone())
    }

    fn extent(&self) -> (f32, f32) {
        let size = self.bounds.get().size;
        (f32::from(size.width), f32::from(size.height))
    }

    /// Before a frame: brings the nodes of a pin just opened into view.
    pub(crate) fn reveal_opened(&mut self) {
        let (width, height) = self.extent();
        let Some(rect) = self.opened_rect() else {
            return;
        };
        let view = self.camera.visible(width, height);
        let Some(opened) = self.opened.as_mut().filter(|one| one.reveal && width > 0.0) else {
            return;
        };
        opened.reveal = false;
        let seen = rect.x >= view.x
            && rect.y >= view.y
            && rect.right() <= view.right()
            && rect.bottom() <= view.bottom();
        if !seen {
            self.camera.x = rect.center().x - view.w / 2.0;
            self.camera.y = rect.center().y - view.h / 2.0;
        }
    }

    /// The box round the nodes of the open pin, in the diagram, once they
    /// are laid out.
    fn opened_rect(&self) -> Option<Rect> {
        let open = self.open_pin().filter(|_| !self.laying_out)?;
        let pin = self.pins.iter().find(|pin| pin.id == open)?;
        let nodes = &self.layout.nodes;
        let rects: Vec<Rect> = pin
            .about
            .iter()
            .filter_map(|id| self.pending.get(id).or_else(|| nodes.get(id)).copied())
            .collect();
        bounds(&rects)
    }

    /// With a frame: tells the owner where the nodes of the open pin are, or
    /// that the view moved from there, and once it rests where they are now.
    pub(crate) fn tell_spots(&mut self, cx: &mut Context<Self>) {
        let (width, height) = self.extent();
        let Some(rect) = self.opened_rect().filter(|_| width > 0.0) else {
            return;
        };
        let now = Spots {
            rect: self.camera.rect_to_screen(rect),
            width,
            height,
        };
        let Some(opened) = self.opened.as_mut() else {
            return;
        };
        if opened.now == Some(now) {
            return;
        }
        let first = opened.now.replace(now).is_none();
        let id = opened.id.clone();
        if first {
            opened.told = Some(now);
            cx.emit(DiagramEvent::Spots {
                id,
                spots: Some(now),
            });
            return;
        }
        if opened.told.take().is_some() {
            cx.emit(DiagramEvent::Spots { id, spots: None });
        }
        // Each move starts the wait anew: the one before is dropped.
        opened.resting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |this, cx| {
                let Some(opened) = this.opened.as_mut() else {
                    return;
                };
                opened.told = opened.now;
                cx.emit(DiagramEvent::Spots {
                    id: opened.id.clone(),
                    spots: opened.now,
                });
            });
        }));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        super::{APART, INSET, Pin, places},
        crate::{
            geometry::{Point, Rect},
            model::Tone,
        },
    };

    fn pin(id: &str, about: &[&str]) -> Pin {
        Pin {
            id: id.to_owned(),
            label: id.to_owned(),
            tone: Tone::Accent,
            about: about.iter().map(|id| (*id).to_owned()).collect(),
        }
    }

    fn at(id: &str) -> Option<Rect> {
        let (x, y) = match id {
            "a" => (100.0, 100.0),
            "b" => (300.0, 200.0),
            "left" => (-500.0, 150.0),
            "below" => (200.0, 900.0),
            _ => return None,
        };
        Some(Rect::new(x, y, 80.0, 40.0))
    }

    #[test]
    fn a_pin_is_on_each_node_in_sight_and_two_stand_side_by_side() {
        let pins = [pin("1", &["a", "b", "left", "gone"]), pin("2", &["a"])];
        let placed = places(&pins, at, (600.0, 400.0));
        let on_a = Point::new(168.0, 100.0);
        assert_eq!(placed, [
            (0, on_a),
            (0, Point::new(368.0, 200.0)),
            (1, Point::new(on_a.x - APART, 100.0)),
        ]);
    }

    #[test]
    fn those_out_of_sight_wait_at_the_edge_and_none_covers_another() {
        let pins = [
            pin("1", &["left"]),
            pin("2", &["left"]),
            pin("3", &["below"]),
            pin("4", &["below"]),
            pin("5", &["gone"]),
        ];
        let placed = places(&pins, at, (600.0, 400.0));
        assert_eq!(placed[0], (0, Point::new(INSET, 170.0)));
        assert_eq!(placed[2], (2, Point::new(240.0, 400.0 - INSET)));
        assert_eq!(placed.len(), 4, "one whose nodes went has none");
        apart(&placed);
    }

    #[test]
    fn a_corner_out_of_sight_keeps_its_pin_in_the_view() {
        let spot = |id: &str| {
            Some(match id {
                "over the top" => Rect::new(100.0, -30.0, 80.0, 40.0),
                "past the right" => Rect::new(560.0, 100.0, 80.0, 40.0),
                _ => return None,
            })
        };
        let pins = [pin("1", &["over the top"]), pin("2", &["past the right"])];
        let placed = places(&pins, spot, (600.0, 400.0));
        assert_eq!(placed, [
            (0, Point::new(168.0, INSET)),
            (1, Point::new(600.0 - INSET, 100.0)),
        ]);
    }

    #[test]
    fn a_corner_full_of_pins_covers_none() {
        let pins: Vec<Pin> = (0..50).map(|n| pin(&n.to_string(), &["far"])).collect();
        for (x, y) in [
            (9_000.0, 9_000.0),
            (-9_000.0, -9_000.0),
            (9_000.0, -9_000.0),
            (300.0, 9_000.0),
        ] {
            let placed = places(&pins, |_| Some(Rect::new(x, y, 80.0, 40.0)), (600.0, 400.0));
            assert_eq!(placed.len(), pins.len());
            apart(&placed);
        }
    }

    fn apart(placed: &[super::Placed]) {
        for (one, (_, a)) in placed.iter().enumerate() {
            for (_, b) in &placed[one + 1..] {
                assert!(a.distance(*b) >= APART, "{placed:?}");
            }
        }
    }
}
