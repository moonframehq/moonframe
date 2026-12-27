//! The rows a `ui.list` builds as it scrolls.

use {
    crate::Ui,
    moonframe_core::{ListScroll, ListWindow, RowHeights},
    rune::Tx,
};

/// Rows built beyond those showing, on each side, as the GPUI list does.
const OVERSCAN: usize = 16;
/// Poll sees the previous frame's offset. Refill while the built rows can
/// still cover a wheel step of up to three rows in either direction.
const REFILL_MARGIN: usize = 3;
/// The most rows built of a list whose rows are as tall as what they hold:
/// Rune lays them all out, as in a column.
const MEASURED_ROWS: usize = 200;

/// The rows such a list of `count` builds: its last if it follows its end.
fn measured_window(count: usize, follow: bool) -> ListWindow {
    let len = count.min(MEASURED_ROWS);
    let start = if follow {
        count - len
    } else {
        0
    };
    ListWindow { start, len }
}

/// Where a `scroll_to` goes among the rows of `window`, `content` pixels
/// tall together: a `y` as it is, and a row as if each were as tall as the
/// others, as Rune does not say where each one is.
fn measured_offset(
    request: ListScroll,
    window: ListWindow,
    content: f32,
    offset: impl FnOnce(ListScroll, &RowHeights) -> f32,
) -> f32 {
    let request = match request {
        ListScroll::Row(row) => ListScroll::Row(row.saturating_sub(window.start).max(1)),
        y @ ListScroll::Y(_) => y,
    };
    let row = content.max(0.) / window.len.max(1) as f32;
    offset(request, &RowHeights::Same(row))
}

impl Ui {
    /// Asks mods for the rows of each list that have scrolled into view.
    pub(crate) fn refill_lists(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        for (key, list) in self.lists.borrow_mut().iter_mut() {
            let position = list.seen.get();
            let (offset, height) = (position.offset[1], position.viewport[1]);
            if height <= 0. {
                continue;
            }
            if list.row_height.measured() {
                let window = measured_window(list.count, list.follow);
                if self
                    .shared
                    .workspace_mut()
                    .set_list_window(&list.owner, &list.id, window)
                {
                    // Asked for once these rows are laid out.
                    changed = true;
                    continue;
                }
                if let Some(request) = list.pending.take() {
                    let content = position.max[1] + height - 2. * list.padding_top;
                    let to = measured_offset(request, window, content, |request, rows| {
                        request.offset(offset, height, list.padding_top, rows, window.len)
                    });
                    let to = to.min(position.max[1]);
                    if (to - offset).abs() > 0.5 {
                        tx.scroll_to_instant(key.clone(), 0., to);
                        changed = true;
                    }
                }
                continue;
            }
            // Act once, after layout provides a viewport. Refill the destination
            // in this poll so jumping beyond the built rows does not flash blank.
            let mut destination = offset;
            let mut count = list.count;
            if let Some(request) = list.pending.take() {
                destination = request
                    .offset(
                        offset,
                        height,
                        list.padding_top,
                        &list.row_height,
                        list.count,
                    )
                    .min(position.max[1]);
            } else if let Some(anchor) = list.anchor.take()
                && let Some((shift, new_count)) = list.prepend_shift(&self.workspace(), &anchor)
            {
                // The old maximum excludes the new rows. Rune clamps this
                // offset against the replacement layout in this frame.
                destination += shift;
                count = new_count;
            }
            if (destination - offset).abs() > 0.5 {
                tx.scroll_to_instant(key.clone(), 0., destination);
                changed = true;
            }
            // Rune measures from the scroll container, row geometry from row zero.
            let shown = list
                .row_height
                .shown(destination - list.padding_top, height, count);
            let built = list.window.start..list.window.start + list.window.len;
            moonframe_core::perf::list(
                "rune",
                &list.owner,
                &list.id,
                count,
                height,
                &shown,
                &built,
            );
            if shown.start.saturating_sub(REFILL_MARGIN) < built.start
                || shown.end.saturating_add(REFILL_MARGIN).min(count) > built.end
            {
                let start = shown.start.saturating_sub(OVERSCAN);
                let window = ListWindow {
                    start,
                    len: (shown.len() + 2 * OVERSCAN).min(count - start),
                };
                changed |=
                    self.shared
                        .workspace_mut()
                        .set_list_window(&list.owner, &list.id, window);
            }
        }
        self.touched.set(self.touched.get() || changed);
        changed
    }
}
