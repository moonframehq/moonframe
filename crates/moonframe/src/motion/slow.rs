//! Developer > Slow Animations: every animation in the app at a tenth of its
//! speed, to watch how it moves. Frames read the time from [`now`] rather
//! than [`Instant::now`]. While the switch is on, `now` advances a tenth as
//! fast from the moment it was turned on; turning it off returns to the
//! real time, so whatever is mid-way finishes at once.
//!
//! The switch is process-wide, like the menu bar that holds it.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// How many times slower animations run while the switch is on.
const FACTOR: u32 = 10;

/// When slow motion was turned on, while it is.
static SINCE: Mutex<Option<Instant>> = Mutex::new(None);

fn since() -> Option<Instant> {
    SINCE.lock().map_or(None, |since| *since)
}

/// Turns slow motion on or off.
pub(crate) fn set_slow(slow: bool) {
    if let Ok(mut since) = SINCE.lock() {
        *since = slow.then(Instant::now);
    }
}

/// Whether animations run slowly.
pub(crate) fn is_slow() -> bool {
    since().is_some()
}

/// Scales `duration` by [`FACTOR`] while slow motion is on.
pub(crate) fn scale(duration: Duration) -> Duration {
    scale_when(duration, is_slow())
}

fn scale_when(duration: Duration, slow: bool) -> Duration {
    if slow {
        duration.saturating_mul(FACTOR)
    } else {
        duration
    }
}

/// The time of the film this thread makes, which passes with its pictures and
/// not with the clock.
#[cfg(all(feature = "replay", target_os = "macos"))]
mod film {
    use std::{cell::Cell, time::Instant};
    thread_local! {
        pub(super) static TIME: Cell<Option<Instant>> = const { Cell::new(None) };
    }
}

/// From here on, animations read `time`.
#[cfg(all(feature = "replay", target_os = "macos"))]
pub(crate) fn set_film_time(time: Instant) {
    film::TIME.set(Some(time));
}

/// The time animations read: the real time, or while slow motion is on,
/// time that has passed a tenth as fast since it was turned on.
pub(crate) fn now() -> Instant {
    #[cfg(all(feature = "replay", target_os = "macos"))]
    if let Some(film) = film::TIME.get() {
        return film;
    }
    at(Instant::now(), since())
}

fn at(real: Instant, since: Option<Instant>) -> Instant {
    match since {
        Some(since) => since + real.saturating_duration_since(since) / FACTOR,
        None => real,
    }
}

#[cfg(test)]
mod tests {
    use {super::*, std::time::Duration};

    #[test]
    fn slow_time_passes_a_tenth_as_fast_from_when_it_was_turned_on() {
        let on = Instant::now();
        let later = on + Duration::from_secs(10);
        assert_eq!(at(later, None), later);
        assert_eq!(at(later, Some(on)), on + Duration::from_secs(1));
        assert_eq!(at(on, Some(on)), on, "no jump when it turns on");
        // Time read before the switch stays where it was.
        let earlier = on.checked_sub(Duration::from_secs(1)).unwrap_or(on);
        assert_eq!(at(earlier, Some(on)), on);
    }

    #[test]
    fn slow_motion_scales_durations_by_factor() {
        let base = Duration::from_secs(1);
        assert_eq!(scale_when(base, false), base);
        assert_eq!(scale_when(base, true), Duration::from_secs(10));
    }
}
