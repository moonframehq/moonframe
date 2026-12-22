//! Room for what a mod is about to show (`app:grow`): the window eases to its
//! new size, a step each frame, in time with a pane sliding in, and moves
//! over where it would leave the screen.

mod place;

use {
    crate::motion,
    gpui_kit::{App, Window, px, size},
    moonframe_core::Curve,
    std::{
        cell::Cell,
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
    /// How far it moves in all, right and down, and has so far.
    shift: (f32, f32),
    shifted: Rc<Cell<(f32, f32)>>,
    /// It is as large as asked: nothing is left to do.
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

    /// What is left to move at `now`, taken as done.
    fn take_shift(&self, now: Instant) -> (f32, f32) {
        let amount = self.amount(now.saturating_duration_since(self.began));
        let due = (
            (self.shift.0 * amount).round(),
            (self.shift.1 * amount).round(),
        );
        let so_far = self.shifted.replace(due);
        (due.0 - so_far.0, due.1 - so_far.1)
    }
}

/// Makes `window` at least `wanted` as far as its screen has room, over
/// `duration` (what the stylesheet makes of [`duration`]); a window filling
/// the screen stays as it is.
pub(super) fn grow_within(
    window: &mut Window,
    wanted: (f32, f32),
    scaled: impl FnOnce(Duration) -> Duration,
    cx: &App,
) {
    if window.is_fullscreen() || window.is_maximized() {
        return;
    }
    let scale = crate::zoom::scale();
    let now = window.viewport_size();
    let from = (f32::from(now.width), f32::from(now.height));
    let room = window.display(cx).map_or(wanted, |display| {
        let room = display.visible_bounds().size;
        (f32::from(room.width), f32::from(room.height))
    });
    let to = (
        (wanted.0 * scale).min(room.0).max(from.0),
        (wanted.1 * scale).min(room.1).max(from.1),
    );
    if to == from {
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
        shift: place::shift(window, to),
        shifted: Rc::default(),
        finished: Rc::default(),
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
    window.resize(size(px(width), px(height)));
    place::nudge(window, growth.take_shift(now), cx);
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
mod tests {
    use super::*;

    fn growth(duration: Duration) -> Growth {
        Growth {
            from: (680.0, 480.0),
            to: (1180.0, 760.0),
            shift: (-30.0, -133.0),
            shifted: Rc::default(),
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
    fn its_moves_add_up_to_the_whole_way() {
        let growth = growth(Duration::from_millis(320));
        let mut place = (0.0, 0.0);
        for frame in 0..40 {
            let by = growth.take_shift(growth.began + Duration::from_micros(8_333) * frame);
            assert!(by.0 <= 0.0 && by.1 <= 0.0, "{by:?} goes back");
            place = (place.0 + by.0, place.1 + by.1);
        }
        assert_eq!(place, growth.shift);
    }

    #[test]
    fn with_animations_off_it_is_there_at_once() {
        let growth = growth(Duration::ZERO);
        assert_eq!(growth.at(growth.began), (growth.to, true));
    }
}
