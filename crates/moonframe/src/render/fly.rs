//! A row or column with `fly`: when its mod draws it in another container,
//! or at another position among its siblings, it travels there from where it
//! was instead of jumping, as its `transition` says. A card that changes
//! columns lifts over the board and crosses it in a slight arc; the ones
//! that make way for it slide along.
//!
//! The view says only where things are. This remembers where each one was
//! last drawn on screen, and while it travels draws it shifted back toward
//! there. What it leaves and what it joins are laid out as they will be, so
//! nothing else has to know. Lifted by a `carry`, it follows the pointer
//! itself, and sets out from there once let go: to its new place, or back to
//! the one it left. A change of size around it (a divider dragged,
//! a window resized) is not a move: it stays with its place.

use {
    super::{Cx, Painter, Place, carry, confined, pointer::Sender},
    crate::motion::{is_reduced, now, scale},
    gpui_kit::*,
    moonframe_core::{Action, Curve, Data, Fly, Style, TransitionKind},
    std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        rc::Rc,
        time::{Duration, Instant},
    },
};

mod held;

/// How high an arc rises, for each pixel crossed, and at most.
const ARC: f32 = 0.06;
const HIGHEST: f32 = 24.;
/// Less than this is layout's rounding, not a move: what rides on something
/// that flies is not to set out by itself, over everything, for a pixel.
const SLACK: f32 = 2.;
/// How long one not drawn is remembered, so that what moved while its tab was
/// hidden still lands.
const FORGET: Duration = Duration::from_secs(600);

thread_local! {
    /// Where each was, by window, mod and name.
    static KNOWN: RefCell<HashMap<Rc<str>, Known>> = RefCell::new(HashMap::new());
}

struct Known {
    spot: Spot,
    /// Where it was last seen on screen, mid-flight included, and the part
    /// of the window that showed it.
    at: Point<Pixels>,
    clip: Bounds<Pixels>,
    /// The frame that drew it, and when.
    frame: u64,
    seen: Instant,
    flight: Option<Flight>,
    held: Option<Held>,
    /// Waits to say it has landed; dropped, and so unsaid, if it moves on.
    landing: Option<Task<()>>,
    /// Lifted before it had landed, which it says once let go and down.
    owes: bool,
}

/// A drag that has it.
#[derive(Clone, Copy, Debug)]
struct Held {
    /// Where the pointer lifted it, and where it was then.
    lifted_at: Point<Pixels>,
    from: Point<Pixels>,
}

/// How it is drawn away from its place.
enum Away {
    Flying(Point<Pixels>, Option<Bounds<Pixels>>),
    Held(Point<Pixels>),
}

/// A place in the view: a container, and a position in it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Spot {
    container: String,
    index: usize,
}

/// How it goes, from its `transition`, already scaled.
#[derive(Clone, Copy, Debug)]
struct Pace {
    delay: Duration,
    duration: Duration,
    curve: Curve,
}

#[derive(Clone, Copy, Debug)]
struct Flight {
    /// How far from its new place it began.
    from: Point<Pixels>,
    started: Instant,
    pace: Pace,
    /// It crosses from one container to another, over everything between,
    /// within what showed it at either end; else it stays in its container.
    over: Option<Bounds<Pixels>>,
}

impl Flight {
    /// How far it still is from its place at `now`; `None` once there.
    fn shift(&self, now: Instant) -> Option<Point<Pixels>> {
        let elapsed = now.saturating_duration_since(self.started);
        let Some(flown) = elapsed.checked_sub(self.pace.delay) else {
            return Some(self.from);
        };
        if flown >= self.pace.duration {
            return None;
        }
        let time = flown.as_secs_f32() / self.pace.duration.as_secs_f32();
        let left = 1. - self.pace.curve.at(time);
        let arc = if self.over.is_some() {
            let height = (f32::from(self.from.x).abs() * ARC).min(HIGHEST);
            height * (time * std::f32::consts::PI).sin()
        } else {
            0.
        };
        Some(point(self.from.x * left, self.from.y * left - px(arc)))
    }
}

/// What a stack that flies is known by, in all windows; `None` where nothing
/// does, as in a preview.
pub(super) fn key(fly: &Fly, painter: &Painter<'_, '_>, place: &Place<'_>) -> Option<Rc<str>> {
    let window = painter.window.filter(|_| !painter.preview)?;
    Some(format!("{window:?}/{}/{}", place.owner, fly.name).into())
}

/// `element`, the stack drawn at `place`, as it flies, known by `key`.
pub(super) fn wrap(
    element: AnyElement,
    fly: Option<(&Fly, Rc<str>)>,
    style: &Style,
    painter: &Painter<'_, '_>,
    place: &Place<'_>,
    cx: Cx,
) -> AnyElement {
    let Some((fly, key)) = fly else {
        return element;
    };
    let sheet = painter.workspace.stylesheet();
    let pace = style
        .transition
        .filter(|transition| transition.kind != TransitionKind::None)
        .map(|transition| Pace {
            delay: sheet.scaled(style.delay.unwrap_or(transition.delay)),
            duration: sheet.scaled(transition.duration),
            curve: transition.curve,
        });
    let landed = match &fly.landed {
        Some(Action::Send { to, msg }) => {
            let sender = Sender {
                app: cx.entity().downgrade(),
                owner: place.owner.to_owned(),
                to: to.clone(),
            };
            Some((sender, msg.clone()))
        },
        _ => None,
    };
    let container = place.path.rsplit_once('/').map_or("", |(path, _)| path);
    let held = Rc::default();
    Flier {
        inner: Some(held::liftable(element, Rc::clone(&held))),
        key,
        spot: Spot {
            container: container.to_owned(),
            index: place.index,
        },
        pace,
        landed,
        frame: painter.frame,
        priority: painter.layer,
        held,
    }
    .into_any_element()
}

struct Flier {
    /// Taken by the window to draw last while it crosses.
    inner: Option<AnyElement>,
    key: Rc<str>,
    spot: Spot,
    pace: Option<Pace>,
    landed: Option<(Sender, Data)>,
    frame: u64,
    priority: usize,
    /// Drawn under the pointer, away from its place.
    held: Rc<Cell<bool>>,
}

impl Flier {
    /// Notes that it is drawn with its place at `here`, showing within
    /// `clip`, and starts it off if that is a new one. How it flies now.
    fn step(
        &mut self,
        here: Point<Pixels>,
        clip: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Away> {
        let now = now();
        let lifted_at = carry::lifted(&self.key, cx);
        let wait = self.pace.map_or(Duration::ZERO, |pace| {
            scale(pace.delay.saturating_add(pace.duration))
        });
        KNOWN.with_borrow_mut(|known| {
            let Some(it) = known.get_mut(&self.key) else {
                if known.len().is_multiple_of(64) {
                    known.retain(|_, it| now.saturating_duration_since(it.seen) < FORGET);
                }
                known.insert(self.key.clone(), Known {
                    spot: self.spot.clone(),
                    at: here,
                    clip,
                    frame: self.frame,
                    seen: now,
                    flight: None,
                    held: None,
                    // Its first place is one it arrives at too: a view that
                    // waits for it would wait for ever.
                    landing: self
                        .landed
                        .take()
                        .map(|(sender, msg)| land(sender, msg, wait, window, cx)),
                    owes: false,
                });
                return None;
            };
            let moved = it.spot != self.spot;
            // Drawn twice in one frame, as a mod mounted twice is: only the
            // first is followed, or each would chase the other for ever.
            if moved && it.frame == self.frame {
                return None;
            }
            let let_go = lifted_at.is_none() && it.held.take().is_some();
            if moved || let_go {
                let from = it.at - here;
                let near = f32::from(from.x).abs() < SLACK && f32::from(from.y).abs() < SLACK;
                // One that was not on screen just before is simply there.
                let seen = super::stack_measure::drawn_just_before(Some(it.frame), self.frame);
                it.flight = self
                    .pace
                    .filter(|pace| !pace.duration.is_zero())
                    .filter(|_| seen && !near && !is_reduced())
                    .map(|pace| Flight {
                        from,
                        started: now,
                        pace,
                        // Let go, it is over the board until it is down,
                        // wherever the mod then has it go.
                        over: (let_go
                            || it.flight.is_some_and(|flight| flight.over.is_some())
                            || it.spot.container != self.spot.container)
                            .then(|| it.clip.union(&clip)),
                    });
            }
            if moved || (let_go && it.owes) {
                it.owes = false;
                it.landing = self
                    .landed
                    .take()
                    .map(|(sender, msg)| land(sender, msg, wait, window, cx));
                it.spot = self.spot.clone();
            }
            it.frame = self.frame;
            it.seen = now;
            if let Some(lifted_at) = lifted_at {
                let from = match it.held {
                    Some(held) if held.lifted_at == lifted_at => held.from,
                    _ => it.at,
                };
                it.held = Some(Held { lifted_at, from });
                it.flight = None;
                it.owes |= it.landing.take().is_some_and(|landing| !landing.is_ready());
                it.at = from + window.mouse_position() - lifted_at;
                it.clip = confined::area(window);
                return Some(Away::Held(it.at - here));
            }
            let shift = it.flight.and_then(|flight| flight.shift(now));
            let over = it.flight.and_then(|flight| flight.over);
            if shift.is_none() {
                it.flight = None;
            }
            it.at = here + shift.unwrap_or_default();
            it.clip = clip;
            shift.map(|shift| Away::Flying(shift, over))
        })
    }
}

/// Sends `msg` after `wait`. A timer rather than the last frame of the
/// flight, so that it comes with motion reduced too.
fn land(sender: Sender, msg: Data, wait: Duration, window: &Window, cx: &App) -> Task<()> {
    window.spawn(cx, async move |cx| {
        cx.background_executor().timer(wait).await;
        let _ = cx.update(|window, cx| sender.send(msg, window, cx));
    })
}

impl Element for Flier {
    type PrepaintState = ();
    type RequestLayoutState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let id = match &mut self.inner {
            Some(inner) => inner.request_layout(window, cx),
            None => window.request_layout(gpui_kit::Style::default(), [], cx),
        };
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let clip = window.content_mask().bounds;
        let flying = self.step(bounds.origin, clip, window, cx);
        let Some(mut inner) = self.inner.take() else {
            return;
        };
        let (shift, over) = match flying {
            None => {
                inner.prepaint(window, cx);
                self.inner = Some(inner);
                return;
            },
            // The pointer draws the next frame as it moves.
            Some(Away::Held(shift)) => {
                self.held.set(true);
                (shift, Some(confined::area(window)))
            },
            Some(Away::Flying(shift, over)) => {
                window.request_animation_frame();
                (shift, over)
            },
        };
        // Under a menu of the host's, no layer may draw over it.
        if let Some(bounds) = over.filter(|_| !confined::is_flat(window)) {
            let offset = window.element_offset() + shift;
            window.defer_draw(inner, offset, self.priority, Some(ContentMask { bounds }));
            return;
        }
        window.with_element_offset(shift, |window| inner.prepaint(window, cx));
        self.inner = Some(inner);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.held.get() {
            held::left_behind(bounds, window, cx);
        }
        if let Some(inner) = &mut self.inner {
            inner.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ARC, Bounds, Curve, Duration, Flight, Instant, Pace, point, px};

    fn flight(over: bool) -> Flight {
        Flight {
            from: point(px(-200.), px(50.)),
            started: Instant::now(),
            pace: Pace {
                delay: Duration::from_millis(100),
                duration: Duration::from_millis(200),
                curve: Curve::Linear,
            },
            over: over.then(Bounds::default),
        }
    }

    #[test]
    fn it_waits_where_it_was_then_goes_and_is_there() {
        let flight = flight(false);
        let at = |ms| flight.shift(flight.started + Duration::from_millis(ms));
        assert_eq!(at(0), Some(flight.from));
        assert_eq!(at(99), Some(flight.from));
        let half = at(200).unwrap_or_default();
        assert!((f32::from(half.x) + 100.).abs() < 0.01);
        assert!((f32::from(half.y) - 25.).abs() < 0.01);
        assert_eq!(at(300), None);
    }

    #[test]
    fn only_one_that_crosses_rises() {
        let (across, along) = (flight(true), flight(false));
        let half = Duration::from_millis(200);
        let y = |flight: &Flight| {
            let shift = flight.shift(flight.started + half).unwrap_or_default();
            f32::from(shift.y)
        };
        assert!((y(&along) - y(&across) - 200. * ARC).abs() < 0.01);
    }
}
