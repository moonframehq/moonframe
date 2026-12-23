//! The rows each `ui.list` drew, kept for the next frame so a keyed row
//! that goes can still be drawn while it leaves, and one that changes place
//! can ease there from where it was.
//!
//! Only lists with a row that has a transition are kept, and only those
//! rows keep their drawing. Lists a frame does not draw are carried over
//! within a budget of lists and rows, so a mod that draws its list under a
//! new path every frame keeps no more than that budget alive.

use {
    moonframe_core::{ListWindow, Node, Transition},
    std::{
        collections::HashMap,
        rc::Rc,
        time::{Duration, Instant},
    },
};

/// How long a list not drawn keeps its rows for a leave to play.
const KEPT_FOR: Duration = Duration::from_secs(60);
/// The most lists carried over to a frame, those drawn last first.
const KEPT_LISTS: usize = 32;
/// The most rows, all lists together, carried over to a frame.
const KEPT_ROWS: usize = 2 * ListWindow::MAX;

/// A `ui.list`'s rows as last drawn, and those still leaving.
pub(crate) struct ListRows {
    pub(crate) rows: Vec<ListRow>,
    /// How many rows the list had, built or not.
    pub(crate) count: usize,
    pub(crate) seen: Instant,
}

pub(crate) struct ListRow {
    /// `None` for a row without a key: only where it was is known.
    pub(crate) key: Option<String>,
    /// Its row number; for one leaving, that of the row it sits above.
    pub(crate) index: usize,
    /// Its top among the rows, leaving ones above it included, in pixels.
    pub(crate) top: f32,
    /// Its height at rest, in pixels.
    pub(crate) height: f32,
    /// How it leaves, from its rules, with its last drawing; `None` when it
    /// goes at once.
    pub(crate) leaves: Option<Leaves>,
    pub(crate) leaving: bool,
    /// How it eases to its place after the rows changed order; one leaving
    /// goes on with the move it was on.
    pub(crate) moving: Option<Moving>,
}

/// A row on its way to a new place, or fading in where it now is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moving {
    /// How far below its place it started, in pixels; above, when negative.
    pub(crate) from: f32,
    /// How opaque it started, from 0 to 1: 0 when it was not built before
    /// the change, so where it came from is not known and it fades in.
    pub(crate) shown: f32,
    pub(crate) started: Instant,
    pub(crate) transition: Transition,
}

impl Moving {
    /// How much of the move is done at `now`, eased, from 0 to 1; `None`
    /// once it is over. Until its delay is over it holds where it was.
    pub(crate) fn done(&self, now: Instant) -> Option<f32> {
        let elapsed = now
            .saturating_duration_since(self.started + self.transition.delay)
            .as_secs_f32();
        let time = elapsed / self.transition.duration.as_secs_f32();
        (time < 1.0).then(|| self.transition.curve.at(time))
    }

    /// How far below its place the row is at `now`.
    pub(crate) fn offset(&self, now: Instant) -> f32 {
        self.done(now).map_or(0.0, |done| self.from * (1.0 - done))
    }

    /// How opaque the row is at `now`, from 0 to 1.
    pub(crate) fn opacity(&self, now: Instant) -> f32 {
        self.done(now).map_or(1.0, |done| {
            (self.shown + (1.0 - self.shown) * done).clamp(0.0, 1.0)
        })
    }
}

/// How a row leaves, and what it looked like.
#[derive(Clone)]
pub(crate) struct Leaves {
    pub(crate) node: Rc<Node>,
    pub(crate) transition: Transition,
}

/// The rows each list drew, by list path.
pub(crate) type Lists = HashMap<String, Rc<ListRows>>;

/// What of `last` a new frame starts with: the lists drawn most recently,
/// within the budget, and none not drawn for [`KEPT_FOR`].
pub(super) fn carry(last: &Lists, now: Instant) -> Lists {
    let mut recent: Vec<(&String, &Rc<ListRows>)> = last
        .iter()
        .filter(|(_, rows)| now.saturating_duration_since(rows.seen) < KEPT_FOR)
        .collect();
    recent.sort_by_key(|(_, rows)| std::cmp::Reverse(rows.seen));
    let mut kept = 0;
    recent
        .into_iter()
        .take(KEPT_LISTS)
        .take_while(|(_, rows)| {
            kept += rows.rows.len();
            kept <= KEPT_ROWS
        })
        .map(|(path, rows)| (path.clone(), rows.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use {
        super::{KEPT_FOR, KEPT_LISTS, KEPT_ROWS, ListRow, ListRows, Lists, carry},
        std::{
            rc::Rc,
            time::{Duration, Instant},
        },
    };

    fn rows(count: usize, seen: Instant) -> Rc<ListRows> {
        Rc::new(ListRows {
            rows: (0..count)
                .map(|index| ListRow {
                    key: Some(index.to_string()),
                    index,
                    top: 0.0,
                    height: 20.0,
                    leaves: None,
                    leaving: false,
                    moving: None,
                })
                .collect(),
            count,
            seen,
        })
    }

    #[test]
    fn lists_not_drawn_for_long_are_dropped() {
        let start = Instant::now();
        let last: Lists = [("list".to_owned(), rows(3, start))].into();
        assert!(carry(&last, start + Duration::from_secs(1)).contains_key("list"));
        assert!(carry(&last, start + KEPT_FOR).is_empty());
    }

    #[test]
    fn a_list_under_a_new_path_each_frame_keeps_a_bounded_few() {
        let start = Instant::now();
        let mut last = Lists::new();
        for frame in 0..10 * KEPT_LISTS {
            let now = start + Duration::from_millis(frame as u64);
            last = carry(&last, now);
            last.insert(format!("list-{frame}"), rows(10, now));
        }
        assert!(last.len() <= KEPT_LISTS + 1, "{}", last.len());
        // The newest are those kept.
        assert!(last.contains_key(&format!("list-{}", 10 * KEPT_LISTS - 2)));
    }

    #[test]
    fn rows_carried_over_stay_within_the_budget() {
        let start = Instant::now();
        let big = KEPT_ROWS / 2 + 1;
        let last: Lists = (0..4)
            .map(|frame| {
                (
                    format!("list-{frame}"),
                    rows(big, start + Duration::from_millis(frame)),
                )
            })
            .collect();
        let kept = carry(&last, start + Duration::from_secs(1));
        let total: usize = kept.values().map(|rows| rows.rows.len()).sum();
        assert!(total <= KEPT_ROWS, "{total}");
        assert!(kept.contains_key("list-3"), "the newest is kept");
    }
}
