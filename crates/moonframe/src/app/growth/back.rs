//! What `app:grow "back"` returns a window to: its size before the grows
//! that made it larger, kept only while it is still the size they left it,
//! so a window the user resized since stays as they made it.

use {gpui_kit::WindowId, std::cell::RefCell};

/// The most windows remembered; the oldest go first.
const KEPT: usize = 16;

/// A window's size before its grows, and the size they leave it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Taken {
    before: (f32, f32),
    end: (f32, f32),
}

thread_local! {
    static TAKEN: RefCell<Vec<(WindowId, Taken)>> = const { RefCell::new(Vec::new()) };
}

/// Whether two sizes are the same within a point, as a window's measures
/// round.
fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() <= 1.0 && (a.1 - b.1).abs() <= 1.0
}

/// Notes that `window` grows from `from` to `to`. `under_way` is where a
/// growth already under way was taking it: a grow joining the earlier ones
/// keeps their size before.
pub(super) fn grew(
    window: WindowId,
    from: (f32, f32),
    to: (f32, f32),
    under_way: Option<(f32, f32)>,
) {
    TAKEN.with_borrow_mut(|taken| {
        let at = under_way.unwrap_or(from);
        let before = match taken.iter().position(|(id, _)| *id == window) {
            Some(index) => {
                let (_, earlier) = taken.remove(index);
                if near(earlier.end, at) {
                    earlier.before
                } else {
                    from
                }
            },
            None => from,
        };
        taken.push((window, Taken { before, end: to }));
        if taken.len() > KEPT {
            taken.remove(0);
        }
    });
}

/// The size to give `window` back, at `now` or on its way to `under_way`:
/// None when it has not grown, or was resized since. The size before stays
/// kept, now as where the window goes, so a grow that stops it on the way
/// back still knows it.
pub(super) fn taken(
    window: WindowId,
    now: (f32, f32),
    under_way: Option<(f32, f32)>,
) -> Option<(f32, f32)> {
    TAKEN.with_borrow_mut(|taken| {
        let index = taken.iter().position(|(id, _)| *id == window)?;
        let kept = &mut taken[index].1;
        if !near(kept.end, under_way.unwrap_or(now)) {
            taken.remove(index);
            return None;
        }
        kept.end = kept.before;
        Some(kept.before)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAUNCHER: (f32, f32) = (680.0, 136.0);
    const CHAT: (f32, f32) = (680.0, 480.0);

    #[test]
    fn a_window_goes_back_to_its_size_before_its_grows() {
        let window = WindowId::from(21);
        grew(window, LAUNCHER, CHAT, None);
        // Another grow on the way there joins it.
        grew(window, (680.0, 300.0), (1180.0, 760.0), Some(CHAT));
        assert_eq!(taken(window, (1180.0, 760.0), None), Some(LAUNCHER));
        // Back there, it has nothing more to give.
        assert_eq!(taken(window, LAUNCHER, None), Some(LAUNCHER));
        // Before its grow is over, too.
        grew(window, LAUNCHER, CHAT, None);
        assert_eq!(taken(window, (680.0, 210.0), Some(CHAT)), Some(LAUNCHER));
    }

    #[test]
    fn a_grow_that_stops_the_way_back_keeps_the_size_before() {
        let window = WindowId::from(23);
        grew(window, LAUNCHER, CHAT, None);
        assert_eq!(taken(window, CHAT, None), Some(LAUNCHER));
        // Grown again before the shrink's first step: the window is still
        // as large as asked.
        grew(window, CHAT, CHAT, Some(LAUNCHER));
        assert_eq!(taken(window, CHAT, None), Some(LAUNCHER));
        // Grown again halfway back.
        grew(window, (680.0, 300.0), CHAT, Some(LAUNCHER));
        assert_eq!(taken(window, (680.0, 400.0), Some(CHAT)), Some(LAUNCHER));
    }

    #[test]
    fn a_window_the_user_resized_stays_so() {
        let window = WindowId::from(22);
        assert_eq!(taken(window, CHAT, None), None);
        grew(window, LAUNCHER, CHAT, None);
        assert_eq!(taken(window, (900.0, 600.0), None), None);
        // A grow after a resize starts from the size the user made.
        grew(window, LAUNCHER, CHAT, None);
        grew(window, (900.0, 400.0), (900.0, 480.0), None);
        assert_eq!(taken(window, (900.0, 480.0), None), Some((900.0, 400.0)));
    }
}
