//! Keyed rows of a `ui.list` that change order: a row with a `key` and a
//! `transition` in its rules eases from where it was drawn to its new place.
//! One that was not built before the change, as it was scrolled out of what
//! is built, fades in at its place.
//!
//! Only a change of order plays. Rows arriving, or growing as their text
//! does, move the ones under them at once, as they do in a list whose rows
//! have no transition. Of the rows not built only how many there are is
//! known, so a row is taken to have come from among them when it arrives in a
//! list that stays as long, and no row that was built went to make up for it.

use {
    crate::motion::{ListRow, ListRows, Moving},
    std::{
        collections::{HashMap, HashSet},
        time::Instant,
    },
};

/// Less than this is layout's rounding, not a move.
const SLACK: f32 = 0.5;

/// Where a moving row is drawn this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Step {
    /// How far below its place, in pixels; above, when negative.
    pub(super) offset: f32,
    /// How opaque it is, from 0 to 1.
    pub(super) shows: f32,
}

/// A row in its place.
pub(super) const REST: Step = Step {
    offset: 0.0,
    shows: 1.0,
};

impl Step {
    /// Where a row on this move is drawn at `at`.
    pub(super) fn of(moving: &Moving, at: Instant) -> Self {
        Self {
            offset: moving.offset(at),
            shows: moving.opacity(at),
        }
    }
}

/// The frame rows are planned for.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    /// How many rows the list has, built or not.
    pub(super) count: usize,
    /// How much further down its rows the box shows from than it did.
    pub(super) scrolled: f32,
    /// How tall the box is.
    pub(super) height: f32,
    /// Motion is reduced: every row is in its place at once.
    pub(super) reduced: bool,
    pub(super) at: Instant,
}

/// Where each row built is drawn this frame; `None` for one in its place.
pub(super) struct Moves(Vec<Option<Step>>);

impl Moves {
    /// Compares the rows built `now`, their places known, with the ones the
    /// list drew `before`, and notes in `now` how each moves.
    pub(super) fn plan(before: Option<&ListRows>, now: &mut [ListRow], frame: Frame) -> Self {
        let Some(before) = before.filter(|_| !frame.reduced) else {
            return Self(Vec::new());
        };
        let at = frame.at;
        let was: HashMap<&str, &ListRow> = before
            .rows
            .iter()
            .filter(|row| !row.leaving)
            .filter_map(|row| Some((row.key.as_deref()?, row)))
            .collect();
        let reordered = reordered(before, &was, now, frame.count);
        let steps = now
            .iter_mut()
            .map(|row| {
                let transition = row.leaves.as_ref()?.transition;
                let was = row.key.as_deref().and_then(|key| was.get(key));
                let moving = was.and_then(|was| was.moving);
                row.moving = if reordered {
                    let from = was.map_or(0.0, |was| {
                        let drawn = was.top + moving.map_or(0.0, |moving| moving.offset(at));
                        // From just out of the box at most: the rest of a
                        // long way would only blur past.
                        let room = if frame.height > 0.0 {
                            frame.height
                        } else {
                            f32::MAX
                        };
                        (drawn - row.top + frame.scrolled).clamp(-room, room)
                    });
                    // One still fading in goes on from as much as shows.
                    let shown = match was {
                        Some(_) => moving.map_or(1.0, |moving| moving.opacity(at)),
                        None => 0.0,
                    };
                    (shown < 1.0 || from.abs() > SLACK).then_some(Moving {
                        from,
                        shown,
                        started: at,
                        transition,
                    })
                } else {
                    moving
                }
                .filter(|moving| moving.done(at).is_some());
                row.moving.map(|moving| Step::of(&moving, at))
            })
            .collect();
        Self(steps)
    }

    /// Whether any row moves, so another frame is due.
    pub(super) fn any(&self) -> bool {
        self.0.iter().any(Option::is_some)
    }

    /// Where the row built `offset`th is drawn, if it moves.
    pub(super) fn at(&self, offset: usize) -> Option<Step> {
        self.0.get(offset).copied().flatten()
    }
}

/// Whether the rows changed order: those both in `was` and `now` are in
/// another one, or a row not built `before` moved in among them.
fn reordered(
    before: &ListRows,
    was: &HashMap<&str, &ListRow>,
    now: &[ListRow],
    count: usize,
) -> bool {
    // The number each row still built had, and the one it has.
    let stayed: Vec<(usize, usize)> = now
        .iter()
        .filter_map(|row| Some((was.get(row.key.as_deref()?)?.index, row.index)))
        .collect();
    if !stayed.is_sorted() {
        return true;
    }
    before.count == count && moved_in(&before.rows, now, &stayed, count)
}

/// Whether a row arrived among the rows that `stayed`, in the same order, to
/// make up for one that went from where no row was built.
fn moved_in(before: &[ListRow], now: &[ListRow], stayed: &[(usize, usize)], count: usize) -> bool {
    let (Some(&first), Some(&last)) = (stayed.first(), stayed.last()) else {
        return false;
    };
    let arrived = first.1 > first.0
        || stayed
            .windows(2)
            .any(|pair| pair[1].1 - pair[0].1 > pair[1].0 - pair[0].0);
    if !arrived {
        return false;
    }
    let start = now.first().map_or(0, |row| row.index);
    let end = now.last().map_or(0, |row| row.index + 1);
    let keys: HashSet<&str> = now.iter().filter_map(|row| row.key.as_deref()).collect();
    // The rows that were built and went, rather than out of what is built.
    let went = || {
        before
            .iter()
            .filter(|row| !row.leaving && row.key.as_deref().is_none_or(|key| !keys.contains(key)))
    };
    // As many rows as the last one moved down by went from under it, and as
    // many as the first one moved up by from above it.
    let under = last.1.saturating_sub(last.0);
    let above = first.0.saturating_sub(first.1);
    let seen_under = || {
        went()
            .filter(|row| row.index > last.0 && (end == count || row.index + under < end))
            .count()
    };
    let seen_above = || {
        went()
            .filter(|row| row.index < first.0 && (start == 0 || row.index >= start + above))
            .count()
    };
    (under > 0 && under > seen_under()) || (above > 0 && above > seen_above())
}

#[cfg(test)]
mod tests;
