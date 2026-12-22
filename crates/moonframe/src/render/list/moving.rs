//! Keyed rows of a `ui.list` that change order: a row with a `key` and a
//! `transition` in its rules eases from where it was drawn to its new place.
//! One that was not built before the change, as it was scrolled out of what
//! is built, fades in at its place.
//!
//! Only a change of order plays. Rows arriving, or growing as their text
//! does, move the ones under them at once, as they do in a list whose rows
//! have no transition.

use {
    crate::motion::{ListRow, Moving, is_reduced},
    std::{collections::HashMap, time::Instant},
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

/// Where each row built is drawn this frame; `None` for one in its place.
pub(super) struct Moves(Vec<Option<Step>>);

impl Moves {
    /// Compares the rows built `now`, their places known, with the ones the
    /// list drew `before`, and notes in `now` how each moves. The box, `height`
    /// tall, shows from `scrolled` further down than it did.
    pub(super) fn plan(
        before: &[ListRow],
        now: &mut [ListRow],
        scrolled: f32,
        height: f32,
        at: Instant,
    ) -> Self {
        let was: HashMap<&str, &ListRow> = before
            .iter()
            .filter(|row| !row.leaving)
            .filter_map(|row| Some((row.key.as_deref()?, row)))
            .collect();
        let reordered = reordered(&was, now) && !is_reduced();
        let steps = now
            .iter_mut()
            .map(|row| {
                let transition = row.leaves.as_ref()?.transition;
                let was = row.key.as_deref().and_then(|key| was.get(key));
                row.moving = if !reordered {
                    was.and_then(|was| was.moving)
                } else {
                    let from = was.map_or(0.0, |was| {
                        let drawn = was.top + was.moving.map_or(0.0, |moving| moving.offset(at));
                        // From just out of the box at most: the rest of a
                        // long way would only blur past.
                        let room = if height > 0.0 {
                            height
                        } else {
                            f32::MAX
                        };
                        (drawn - row.top + scrolled).clamp(-room, room)
                    });
                    (was.is_none() || from.abs() > SLACK).then_some(Moving {
                        from,
                        fades: was.is_none(),
                        started: at,
                        transition,
                    })
                };
                let Some(done) = row.moving.and_then(|moving| moving.done(at)) else {
                    row.moving = None;
                    return None;
                };
                row.moving.map(|moving| Step {
                    offset: moving.offset(at),
                    shows: if moving.fades {
                        done
                    } else {
                        1.0
                    },
                })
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

/// Whether the rows both in `was` and `now` are in another order.
fn reordered(was: &HashMap<&str, &ListRow>, now: &[ListRow]) -> bool {
    let places = now
        .iter()
        .filter_map(|row| was.get(row.key.as_deref()?).map(|was| was.index));
    !places.is_sorted()
}

#[cfg(test)]
mod tests;
