//! Room for what a mod is about to show (`app:grow`): the window eases to its
//! new size around its center, a step each frame, in time with a pane sliding
//! in, and moves over where it would leave the screen. Asked for it `back`, it eases down
//! the same way to its size before.

mod back;
mod place;

use {
    crate::motion,
    gpui_kit::{App, Bounds, Pixels, Window, WindowId, point, px, size},
    moonframe_core::{Curve, Room},
    std::{
        cell::{Cell, RefCell},
        rc::Rc,
        time::{Duration, Instant},
    },
};

/// How long the window takes, before `animation_speed`.
const DURATION: Duration = Duration::from_millis(320);
/// Off quickly, then settling.
const CURVE: Curve = Curve::CubicBezier(0.2, 0.0, 0.0, 1.0);

/// How long after its time a growth is finished without frames: a window
/// behind others draws none, and is to have its room when it is back.
const LATE: Duration = Duration::from_millis(400);

/// One growth under way.
#[derive(Clone)]
struct Growth {
    from: (f32, f32),
    to: (f32, f32),
    /// Where its top left corner goes, if it moves.
    moves: Option<place::Move>,
    /// It is as large as asked, or another took over: nothing is left to do.
    finished: Rc<Cell<bool>>,
    began: Instant,
    duration: Duration,
}

impl Growth {
    /// The size at `now`, and whether that is the last one.
    fn at(&self, now: Instant) -> ((f32, f32), bool) {
        let elapsed = now.saturating_duration_since(self.began);
        if elapsed >= self.duration {
            return (self.to, true);
        }
        let amount = self.amount(elapsed);
        let between = |from: f32, to: f32| (from + (to - from) * amount).round();
        let width = between(self.from.0, self.to.0);
        ((width, between(self.from.1, self.to.1)), false)
    }

    /// How much of the way it is after `elapsed`, 0 to 1.
    fn amount(&self, elapsed: Duration) -> f32 {
        if elapsed >= self.duration {
            return 1.0;
        }
        CURVE.at(elapsed.as_secs_f32() / self.duration.as_secs_f32())
    }

    /// Its top left corner and size at `now`, if the corner moves at all. The
    /// far edges are what rounds, not the size, so none of the four ever goes
    /// a point back on its way.
    fn frame(&self, now: Instant) -> Option<((f32, f32), (f32, f32))> {
        let place::Move { from, to } = self.moves?;
        let amount = self.amount(now.saturating_duration_since(self.began));
        if amount >= 1.0 {
            return Some((to, self.to));
        }
        let edges = |from: f32, to: f32, size: f32, next: f32| {
            let near = from + (to - from) * amount;
            let far = near + size + (next - size) * amount;
            (near.round(), far.round() - near.round())
        };
        let (left, width) = edges(from.0, to.0, self.from.0, self.to.0);
        let (top, height) = edges(from.1, to.1, self.from.1, self.to.1);
        Some(((left, top), (width, height)))
    }
}

thread_local! {
    /// The growths under way, one a window: what each window becomes, and
    /// whether it is there.
    static ACTIVE: RefCell<Vec<(WindowId, Active)>> = const { RefCell::new(Vec::new()) };
}

/// What a window under way becomes, and its [`Growth::finished`].
type Active = ((f32, f32), Rc<Cell<bool>>);

/// What a window becomes when `to` is asked while it grows to `under_way`:
/// large enough for both. None when it is on its way there already.
fn joined(to: (f32, f32), under_way: (f32, f32)) -> Option<(f32, f32)> {
    let both = (to.0.max(under_way.0), to.1.max(under_way.1));
    (both != under_way).then_some(both)
}

/// Where `window`'s growth under way takes it, if one is.
fn under_way(window: WindowId) -> Option<(f32, f32)> {
    ACTIVE.with_borrow(|active| {
        active
            .iter()
            .find(|(id, (_, finished))| *id == window && !finished.get())
            .map(|(_, (to, _))| *to)
    })
}

/// Where the window `id` is, or will be once it has grown.
pub(super) fn settles_at(id: WindowId, cx: &mut App) -> Option<Bounds<Pixels>> {
    let handle = cx.windows().into_iter().find(|of| of.window_id() == id)?;
    handle
        .update(cx, |_, window, _| {
            // Beside one that fills its screen there is no room to look for.
            if window.is_fullscreen() {
                return None;
            }
            let now = window.bounds();
            let Some(to) = under_way(id) else {
                return Some(now);
            };
            let from = window.viewport_size();
            // By how far it moves, as AppKit counts from elsewhere.
            let content = (f32::from(from.width), f32::from(from.height));
            let moved = place::moves(window, content, to)
                .map_or((0., 0.), |place::Move { from, to }| {
                    (to.0 - from.0, to.1 - from.1)
                });
            Some(Bounds {
                origin: now.origin + point(px(moved.0), px(moved.1)),
                size: now.size + size(px(to.0), px(to.1)) - from,
            })
        })
        .ok()
        .flatten()
}

/// Takes `window`'s growth over: the size to grow to for `to`, or None when
/// the one under way already covers it. One that `shrinks` goes to `to`
/// whatever is under way.
fn take_over(
    window: WindowId,
    to: (f32, f32),
    shrinks: bool,
    finished: &Rc<Cell<bool>>,
) -> Option<(f32, f32)> {
    ACTIVE.with_borrow_mut(|active| {
        active.retain(|(_, (_, finished))| !finished.get());
        let slot = active.iter_mut().find(|(id, _)| *id == window);
        let Some((_, (under_way, theirs))) = slot else {
            active.push((window, (to, Rc::clone(finished))));
            return Some(to);
        };
        let to = if shrinks {
            (to != *under_way).then_some(to)?
        } else {
            joined(to, *under_way)?
        };
        theirs.replace(true);
        (*under_way, *theirs) = (to, Rc::clone(finished));
        Some(to)
    })
}

/// Makes `window` at least `wanted` as far as its screen has room, or gives
/// that room back, over `duration` (what the stylesheet makes of
/// [`duration`]); a window filling the screen stays as it is.
pub(super) fn grow_within(
    window: &mut Window,
    wanted: Room,
    scaled: impl FnOnce(Duration) -> Duration,
    cx: &App,
) {
    if window.is_fullscreen() || window.is_maximized() {
        return;
    }
    let now = window.viewport_size();
    let from = (f32::from(now.width), f32::from(now.height));
    let id = window.window_handle().window_id();
    let earlier = under_way(id);
    let (to, shrinks) = match wanted {
        Room::AtLeast { width, height } => {
            let scale = crate::zoom::scale();
            let room = window.display(cx).map_or((width, height), |display| {
                let room = display.visible_bounds().size;
                (f32::from(room.width), f32::from(room.height))
            });
            let to = (
                (width * scale).min(room.0).max(from.0),
                (height * scale).min(room.1).max(from.1),
            );
            (to, false)
        },
        Room::Back => match back::taken(id, from, earlier) {
            Some(before) => (before, true),
            None => return,
        },
    };
    let finished = Rc::default();
    // Even when the window is the size asked already, a growth under way
    // elsewhere stops.
    let Some(to) = take_over(id, to, shrinks, &finished) else {
        return;
    };
    if !shrinks {
        // Even at the size already: one that stops a way back keeps the
        // size to go back to.
        back::grew(id, from, to, earlier);
    }
    if to == from {
        finished.set(true);
        return;
    }
    let duration = if motion::is_reduced() {
        Duration::ZERO
    } else {
        scaled(DURATION)
    };
    let growth = Growth {
        from,
        to,
        moves: place::moves(window, from, to),
        finished,
        began: motion::now(),
        duration,
    };
    if duration.is_zero() {
        return step(growth, window, cx);
    }
    finish_late(growth.clone(), window, cx);
    // As a pane's move: the frame that first draws what it makes room for
    // may be a long one, and is not to use up the time.
    window.on_next_frame(move |window, _| {
        let first = motion::now();
        window.on_next_frame(move |window, cx| {
            let late = motion::held_up(first, motion::now());
            step(
                Growth {
                    began: growth.began + late,
                    ..growth
                },
                window,
                cx,
            );
        });
    });
}

/// Sizes the window for this frame and, until it is there, the next. It
/// asks for no frame once it has grown, and jumps to the end if the window
/// was out of sight meanwhile.
fn step(growth: Growth, window: &mut Window, cx: &App) {
    if growth.finished.get() {
        return;
    }
    let now = motion::now();
    let ((width, height), done) = growth.at(now);
    match growth.frame(now) {
        Some((corner, size)) => place::put(window, corner, size, cx),
        None => window.resize(size(px(width), px(height))),
    }
    growth.finished.set(done);
    if !done {
        window.on_next_frame(move |window, cx| step(growth, window, cx));
    }
}

/// Makes the window as large as asked if its frames have not by then.
fn finish_late(growth: Growth, window: &Window, cx: &App) {
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(growth.duration + LATE).await;
        if !growth.finished.get() {
            // Its time is up, so this is the last step. The window may be gone.
            let ended = Growth {
                duration: Duration::ZERO,
                ..growth
            };
            let _ = handle.update(cx, |_, window, cx| step(ended, window, cx));
        }
    })
    .detach();
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn growth(duration: Duration) -> Growth {
        Growth {
            from: (680.0, 480.0),
            to: (1180.0, 760.0),
            moves: Some(place::Move {
                from: (300.0, 490.0),
                to: (50.0, 350.0),
            }),
            finished: Rc::default(),
            began: Instant::now(),
            duration,
        }
    }

    #[test]
    fn it_only_grows_and_ends_at_the_size_asked_for() {
        let growth = growth(Duration::from_millis(320));
        let mut last = growth.from;
        for frame in 0..38 {
            let (size, done) = growth.at(growth.began + Duration::from_micros(8_333) * frame);
            assert!(
                size.0 >= last.0 && size.1 >= last.1,
                "{size:?} after {last:?}"
            );
            assert!(!done);
            last = size;
        }
        assert_eq!(growth.at(growth.began + growth.duration), (growth.to, true));
    }

    #[test]
    fn it_ends_where_it_was_to_go_and_no_edge_turns_back() {
        let growth = growth(Duration::from_millis(320));
        let edges = |at| {
            let (corner, size) = growth.frame(at).unwrap();
            [-corner.0, -corner.1, corner.0 + size.0, corner.1 + size.1]
        };
        let mut last = edges(growth.began);
        assert_eq!(last, [-300.0, -490.0, 980.0, 970.0]);
        for frame in 0..40 {
            let next = edges(growth.began + Duration::from_micros(8_333) * frame);
            assert!(
                next.iter().zip(last).all(|(next, last)| *next >= last),
                "{next:?} after {last:?}"
            );
            last = next;
        }
        assert_eq!(last, [-50.0, -350.0, 1230.0, 1110.0]);
    }

    #[test]
    fn a_window_has_one_growth_that_covers_all_it_was_asked() {
        let window = WindowId::from(7);
        let other = WindowId::from(8);
        let [first, same, larger, elsewhere] = [(); 4].map(|()| Rc::new(Cell::new(false)));
        assert_eq!(
            take_over(window, (680.0, 480.0), false, &first),
            Some((680.0, 480.0))
        );
        // Asked again on its way: nothing new starts.
        assert_eq!(take_over(window, (680.0, 480.0), false, &same), None);
        assert!(!first.get());
        // Asked for more: the first stops, and the next covers both.
        assert_eq!(
            take_over(window, (1180.0, 400.0), false, &larger),
            Some((1180.0, 480.0))
        );
        assert!(first.get() && !larger.get());
        assert_eq!(
            take_over(other, (680.0, 480.0), false, &elsewhere),
            Some((680.0, 480.0))
        );
        assert!(!larger.get());
        // Once there, it may be asked anew.
        larger.set(true);
        assert_eq!(
            take_over(window, (680.0, 480.0), false, &same),
            Some((680.0, 480.0))
        );
    }

    #[test]
    fn a_shrink_takes_over_whatever_is_under_way() {
        let window = WindowId::from(9);
        let [growing, shrinking] = [(); 2].map(|()| Rc::new(Cell::new(false)));
        assert_eq!(
            take_over(window, (680.0, 480.0), false, &growing),
            Some((680.0, 480.0))
        );
        assert_eq!(
            take_over(window, (680.0, 136.0), true, &shrinking),
            Some((680.0, 136.0))
        );
        assert!(growing.get() && !shrinking.get());
        assert_eq!(under_way(window), Some((680.0, 136.0)));
        // Asked again for the size it already is, the shrink stops there.
        let staying = Rc::new(Cell::new(false));
        assert_eq!(
            take_over(window, (680.0, 480.0), false, &staying),
            Some((680.0, 480.0))
        );
        assert!(shrinking.get());
        let shrunk = Growth {
            from: (680.0, 480.0),
            to: (680.0, 136.0),
            moves: None,
            ..growth(Duration::from_millis(320))
        };
        let (mid, _) = shrunk.at(shrunk.began + Duration::from_millis(100));
        assert!(mid.1 < 480.0 && mid.1 > 136.0, "{mid:?}");
    }

    #[test]
    fn with_animations_off_it_is_there_at_once() {
        let growth = growth(Duration::ZERO);
        assert_eq!(growth.at(growth.began), (growth.to, true));
    }
}
