//! Where a `ui.list` scrolls besides the wheel: to a row or a `y` its
//! `scroll_to` asks for, once each time that changes, and, while scrolled
//! down, along with the row it showed first, so rows arriving above do not
//! push what is being read away. At the top, arrivals join the top, except
//! in a list with `follow`: it grows at its end, so what arrives above is
//! older, and leaves what is being read where it is there too.
//!
//! Prefer an explicit row key, which also supports estimating large prepends
//! beyond the built window. Otherwise follow a unique semantic action and ID
//! only while it can be located in the built rows of this mount.

use {
    gpui_kit::*,
    moonframe_core::{List, ListAnchor, ListScroll, ListScrollTo, RowHeights},
    std::{
        cell::RefCell,
        collections::HashMap,
        time::{Duration, Instant},
    },
};

/// How long a list not drawn is remembered.
const FORGET: Duration = Duration::from_secs(60);
/// Less than this is layout's rounding, not a scroll.
const SLACK: f32 = 0.5;

thread_local! {
    static KEPT: RefCell<HashMap<String, Kept>> = RefCell::new(HashMap::new());
}

#[derive(Default)]
struct Kept {
    /// The list's `id`: another list in its place starts afresh.
    id: String,
    /// The last `scroll_to`, so a redraw does not undo the wheel.
    asked: Option<ListScrollTo>,
    /// Asked for, and waiting for the list's height.
    pending: Option<ListScroll>,
    /// Another frame was asked for, for `pending`: once is enough to lay
    /// the list out; a list that stays without a height (collapsed) waits
    /// for whatever draws it next.
    redrawn: bool,
    anchor: Option<Anchor>,
    /// Anchor shift already resolved by [`super::sync`] before it replaced
    /// `list.rows` for this frame, so [`place`] applies the same decision
    /// instead of re-evaluating [`anchored`] on the replacement rows.
    synced: Option<SyncedAnchor>,
    seen: Option<Instant>,
}

/// Anchor shift resolved during pre-paint sync before `list.rows` was replaced.
#[derive(Clone, Copy, Debug)]
struct SyncedAnchor {
    /// Offset shift decided from the pre-replacement rows (`after_anchor - was`).
    delta: f32,
    /// `list.count` when `delta` was decided.
    count: usize,
}

/// The row a list showed first, while scrolled down.
#[derive(Clone, Debug, PartialEq)]
struct Anchor {
    key: ListAnchor,
    /// Its place among `count` rows then, and its top in the content.
    index: usize,
    top: f32,
    count: usize,
}

/// The list's padding above and below its rows, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Pad {
    pub top: f32,
    pub bottom: f32,
}

/// What [`place`] decided for a `ui.list` this frame.
pub(super) struct Placed {
    pub scrolled: f32,
    pub again: bool,
    /// True when a new `scroll_to` moved the list this frame.
    pub jumped: bool,
    /// The row, from 0, it moved to, if it asked for one.
    pub row: Option<usize>,
}

/// Read-only prediction of where [`place`] will position `list` this frame.
pub(super) struct Predicted {
    pub scrolled: f32,
    /// Anchor shift (`after_anchor - was`) resolved against the current rows.
    pub anchor_delta: f32,
    /// True when a new `scroll_to` will move the list this frame.
    pub jumped: bool,
}

/// Resolves the anchor-adjusted scroll offset and the applied delta for
/// `entry`, honoring any shift already decided by [`super::sync`] before
/// replacing `list.rows` on this frame.
fn resolve_anchor(
    entry: Option<&Kept>,
    synced: Option<SyncedAnchor>,
    was: f32,
    list: &List,
) -> (f32, f32) {
    if was <= SLACK && !list.frame.follow {
        return (was, 0.0);
    }
    let base = match synced {
        Some(synced) if synced.count == list.count => {
            let scrolled = (was + synced.delta).max(0.0);
            return (scrolled, scrolled - was);
        },
        Some(synced) => (was + synced.delta).max(0.0),
        None => was,
    };
    let scrolled = entry
        .and_then(|entry| entry.anchor.as_ref())
        .and_then(|anchor| anchored(anchor, base, list))
        .unwrap_or(base);
    (scrolled, scrolled - was)
}

/// Read-only prediction of where [`place`] will position `list` this frame,
/// without mutating [`KEPT`] or `handle`.
pub(super) fn predict(
    list: &List,
    handle: &ScrollHandle,
    pad: Pad,
    window: Option<WindowId>,
    path: &str,
) -> Predicted {
    let key = format!("{window:?}/{path}");
    let heights = &list.row_height;
    let height = crate::zoom::unscaled(handle.bounds().size.height);
    let was = crate::zoom::unscaled(-handle.offset().y).max(0.0);
    KEPT.with_borrow(|kept| {
        let entry = kept.get(&key).filter(|entry| entry.id == list.id);
        let (mut scrolled, anchor_delta) =
            resolve_anchor(entry, entry.and_then(|entry| entry.synced), was, list);
        let pending = match entry {
            Some(entry) if entry.asked == list.scroll_to => entry.pending,
            _ => list.scroll_to.as_ref().map(|asked| asked.to),
        };
        let known = (height > 0.0).then_some(height);
        let mut jumped = false;
        if let Some(to) = pending
            && (known.is_some() || matches!(to, ListScroll::Y(_)))
        {
            scrolled = target(to, scrolled, known, pad, heights, list.count);
            jumped = true;
        }
        if let Some(height) = known {
            let content = pad.top + heights.total(list.count) + pad.bottom;
            scrolled = scrolled.min((content - height).max(0.0));
        }
        Predicted {
            scrolled,
            anchor_delta,
            jumped,
        }
    })
}

/// Records the anchor decision [`predict`] made before [`super::sync`]
/// replaced `list.rows`, so [`place`] applies the same decision this frame
/// instead of re-running [`anchored`] against the replacement rows.
pub(super) fn after_sync(
    list: &List,
    pad: Pad,
    window: Option<WindowId>,
    path: &str,
    anchor_delta: f32,
    (scrolled, height): (f32, f32),
) {
    let key = format!("{window:?}/{path}");
    let now = Instant::now();
    KEPT.with_borrow_mut(|kept| {
        let entry = kept.entry(key).or_default();
        if entry.id != list.id {
            *entry = Kept {
                id: list.id.clone(),
                ..Kept::default()
            };
        }
        entry.seen = Some(now);
        entry.synced = Some(SyncedAnchor {
            delta: anchor_delta,
            count: list.count,
        });
        entry.anchor = anchor(scrolled, height, pad, list);
    });
}

/// How far down `list` shows this frame, its `handle` moved there: last
/// frame's place, kept on its first row as rows arrive above, then where a
/// new `scroll_to` asks; and whether to draw again, once, for a row asked
/// for before the list has a height.
pub(super) fn place(
    list: &List,
    handle: &ScrollHandle,
    pad: Pad,
    window: Option<WindowId>,
    path: &str,
) -> Placed {
    let key = format!("{window:?}/{path}");
    let now = Instant::now();
    let heights = &list.row_height;
    let height = crate::zoom::unscaled(handle.bounds().size.height);
    let was = crate::zoom::unscaled(-handle.offset().y).max(0.0);
    let placed = KEPT.with_borrow_mut(|kept| {
        kept.retain(|_, entry| {
            entry
                .seen
                .is_none_or(|seen| now.saturating_duration_since(seen) < FORGET)
        });
        let entry = kept.entry(key).or_default();
        if entry.id != list.id {
            *entry = Kept {
                id: list.id.clone(),
                ..Kept::default()
            };
        }
        entry.seen = Some(now);
        let synced = entry.synced.take();
        let (mut scrolled, _) = resolve_anchor(Some(entry), synced, was, list);
        if entry.asked != list.scroll_to {
            entry.pending = list.scroll_to.as_ref().map(|asked| asked.to);
            entry.asked = list.scroll_to.clone();
            entry.redrawn = false;
        }
        let known = (height > 0.0).then_some(height);
        let mut jumped = false;
        let mut row = None;
        if let Some(to) = entry.pending
            && (known.is_some() || matches!(to, ListScroll::Y(_)))
        {
            scrolled = target(to, scrolled, known, pad, heights, list.count);
            entry.pending = None;
            jumped = true;
            if let ListScroll::Row(to) = to {
                row = to.min(list.count).checked_sub(1);
            }
        }
        if let Some(height) = known {
            let content = pad.top + heights.total(list.count) + pad.bottom;
            scrolled = scrolled.min((content - height).max(0.0));
        }
        entry.anchor = anchor(scrolled, height, pad, list);
        let again = entry.pending.is_some() && !entry.redrawn;
        entry.redrawn |= again;
        Placed {
            scrolled,
            again,
            jumped,
            row,
        }
    });
    if (placed.scrolled - was).abs() > SLACK {
        handle.set_offset(point(handle.offset().x, crate::zoom::px(-placed.scrolled)));
    }
    placed
}

/// Follows the row kept in place to where it starts now that the list at
/// `path` has measured its rows, having scrolled along itself.
pub(super) fn measured(window: Option<WindowId>, path: &str, heights: &RowHeights) {
    let key = format!("{window:?}/{path}");
    KEPT.with_borrow_mut(|kept| {
        if let Some(anchor) = kept.get_mut(&key).and_then(|entry| entry.anchor.as_mut()) {
            anchor.top = heights.top(anchor.index);
        }
    });
}

/// How far down to show `to`, from `scrolled`, in a box `height` high
/// when known, its rows under `pad`: a row comes into view only as far as
/// needed (its top when it is taller than the box), a `y` as it is.
pub(super) fn target(
    to: ListScroll,
    scrolled: f32,
    height: Option<f32>,
    pad: Pad,
    heights: &RowHeights,
    count: usize,
) -> f32 {
    to.offset(
        scrolled,
        height.unwrap_or_default(),
        pad.top,
        heights,
        count,
    )
}

/// Where `anchor`'s row is now, scrolled to keep it as far from the box's
/// top as it was at `scrolled`; `None` when it stayed or is not found.
fn anchored(anchor: &Anchor, scrolled: f32, list: &List) -> Option<f32> {
    let count = list.count;
    let shifted = || {
        // One that follows its end also lets go of rows at its start.
        if count < anchor.count && list.frame.follow {
            return anchor.index.checked_sub(anchor.count - count);
        }
        let more = count.checked_sub(anchor.count).filter(|more| *more > 0)?;
        anchor
            .index
            .checked_add(more)
            .filter(|index| *index < count)
    };
    let index = match &anchor.key {
        ListAnchor::Explicit(_) => list.anchor_index(&anchor.key).or_else(shifted)?,
        // A named click is not a request to follow a row through sorting
        // or filtering. Require evidence of a prepend within the built rows.
        ListAnchor::Semantic(_) => {
            let expected = shifted()?;
            list.anchor_index(&anchor.key)
                .filter(|index| *index == expected)?
        },
    };
    let moved = list.row_height.top(index) - anchor.top;
    (moved.abs() > SLACK).then(|| (scrolled + moved).max(0.0))
}

/// The row to follow from `scrolled`, in a box `height` high: the first that
/// shows below `pad`, if it has a key; none at the top, where arrivals join
/// it. In a list with `follow`, the first that has one, at the top too.
fn anchor(scrolled: f32, height: f32, pad: Pad, list: &List) -> Option<Anchor> {
    let count = list.count;
    let heights = &list.row_height;
    let follow = list.frame.follow;
    if (scrolled <= SLACK && !follow) || count == 0 {
        return None;
    }
    let top = (scrolled - pad.top).max(0.0);
    let first = heights.at(top + SLACK, count).min(count - 1);
    let (index, key) = if follow {
        (first..count)
            .take_while(|index| *index == first || heights.top(*index) < top + height)
            .find_map(|index| Some((index, list.row_anchor(index)?)))?
    } else {
        (first, list.row_anchor(first)?)
    };
    Some(Anchor {
        key,
        index,
        top: heights.top(index),
        count,
    })
}

#[cfg(test)]
mod tests;
