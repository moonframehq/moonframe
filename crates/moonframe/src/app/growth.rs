//! Room for what a mod is about to show (`app:grow`): the window eases to its
//! new size, a step each frame, in time with a pane sliding in.

use {
    crate::motion,
    gpui_kit::{App, Window, px, size},
    moonframe_core::Curve,
    std::time::{Duration, Instant},
};

/// How long the window takes, before `animation_speed`.
const DURATION: Duration = Duration::from_millis(320);
/// Off quickly, then settling.
const CURVE: Curve = Curve::CubicBezier(0.2, 0.0, 0.0, 1.0);

/// One growth under way.
#[derive(Clone, Copy)]
struct Growth {
    from: (f32, f32),
    to: (f32, f32),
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
        let amount = CURVE.at(elapsed.as_secs_f32() / self.duration.as_secs_f32());
        let between = |from: f32, to: f32| (from + (to - from) * amount).round();
        let width = between(self.from.0, self.to.0);
        ((width, between(self.from.1, self.to.1)), false)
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
        began: motion::now(),
        duration,
    };
    if duration.is_zero() {
        return step(growth, window);
    }
    // As a pane's move: the frame that first draws what it makes room for
    // may be a long one, and is not to use up the time.
    window.on_next_frame(move |window, _| {
        let first = motion::now();
        window.on_next_frame(move |window, _| {
            let late = motion::held_up(first, motion::now());
            step(
                Growth {
                    began: growth.began + late,
                    ..growth
                },
                window,
            );
        });
    });
}

/// Sizes the window for this frame and, until it is there, the next. It
/// asks for no frame once it has grown, and jumps to the end if the window
/// was out of sight meanwhile.
fn step(growth: Growth, window: &mut Window) {
    let ((width, height), done) = growth.at(motion::now());
    window.resize(size(px(width), px(height)));
    if !done {
        window.on_next_frame(move |window, _| step(growth, window));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn growth(duration: Duration) -> Growth {
        Growth {
            from: (680.0, 480.0),
            to: (1180.0, 760.0),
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
    fn with_animations_off_it_is_there_at_once() {
        let growth = growth(Duration::ZERO);
        assert_eq!(growth.at(growth.began), (growth.to, true));
    }
}
