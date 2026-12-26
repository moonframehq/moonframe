//! `ui.list`: rows, of one height or each its own, in a box that scrolls,
//! of which only those the view built are drawn. Where the box is scrolled
//! says which rows show; when they are not all built, the painter asks the
//! mod for them once the frame is drawn, and the next frame has them.

use {
    super::{Cx, Draw, Painter, Place, styling::FrameExt as _},
    gpui_kit::{component::ActiveTheme, prelude::FluentBuilder as _, *},
    moonframe_core::{Direction, List, ListWindow, Part, Resolved, Space},
};

// keep-sorted start
mod leaving;
mod measured;
mod moving;
mod range;
mod scroll;
mod scrollbar;
mod sync;
mod viewport;
// keep-sorted end

pub(crate) use {
    measured::selecting as selecting_lists,
    sync::{closed as sync_closed, sync as sync_lists},
};

/// Rows built beyond those showing, on each side, so scrolling a little
/// never waits for the mod.
const OVERSCAN: usize = 16;
/// The height assumed before the list has been laid out once.
const FIRST_HEIGHT: f32 = 800.;

/// Both paths use the same containing block, including clipping each row
/// independently of the list's own scroll mask.
fn row(child: AnyElement, top: f32, height: f32) -> Div {
    div()
        .absolute()
        .top(crate::zoom::px(top))
        .left_0()
        .right_0()
        .h(crate::zoom::px(height))
        .flex()
        .flex_col()
        .justify_center()
        .overflow_hidden()
        .child(child)
}

/// Which rows of a list to build next.
trait Wanted {
    /// The rows to build, if those built do not hold the `shown` ones; the
    /// box is `height` tall, its rows scrolled `scrolled` down.
    fn wanted(
        &self,
        window: Option<WindowId>,
        scrolled: f32,
        height: f32,
        shown: &std::ops::Range<usize>,
    ) -> Option<ListWindow>;
}

impl Wanted for List {
    fn wanted(
        &self,
        window: Option<WindowId>,
        scrolled: f32,
        height: f32,
        shown: &std::ops::Range<usize>,
    ) -> Option<ListWindow> {
        if self.row_height.measured() {
            return measured::wanted(self, window, scrolled, height);
        }
        let built = self.start..self.start + self.rows.len();
        (shown.start < built.start || shown.end > built.end).then(|| ListWindow {
            start: shown.start.saturating_sub(OVERSCAN),
            len: shown.len() + 2 * OVERSCAN,
        })
    }
}

impl<'w> Draw<'w> for List {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let look = painter.look(Part::List, &self.look, false, place);
        let handle = painter.motion.scroll(&place.path);
        let rows_of = &self.row_height;
        // Last frame's layout: where it is scrolled (kept on its first row,
        // or moved where `scroll_to` asks), and how tall it is.
        let pad = scroll::Pad {
            top: self
                .frame
                .padding
                .map(Space::pixels)
                .or(look.base.padding.top)
                .unwrap_or(0.0),
            bottom: self
                .frame
                .padding
                .map(Space::pixels)
                .or(look.base.padding.bottom)
                .unwrap_or(0.0),
        };
        sync::remember(painter.window, &place.path, place.owner, &self.id, pad);
        // Decide whether the reader was at the bottom *before* `scroll::place`
        // adjusts the offset for prepended keyed history rows: otherwise a
        // large page prepended above can push the moved offset past the
        // previous `max_offset` and falsely trigger `follow`.
        let was_at_end = self.frame.follow && super::styling::at_vertical_end(&handle);
        // How far down its rows the box showed from as the frame began.
        let showed = crate::zoom::unscaled(-handle.offset().y).max(0.0) - pad.top;
        let from = crate::zoom::unscaled(-handle.offset().y).max(0.0);
        let placed = scroll::place(self, &handle, pad, painter.window, &place.path);
        let mut scrolled = placed.scrolled;
        painter.animating |= placed.again;
        let before = handle.offset().y;
        let mut to_end = (was_at_end && !placed.jumped)
            || self
                .ends
                .as_deref()
                .and_then(|ends| ends.scroll_end.as_ref())
                .is_some_and(|asked| {
                    super::ends::would_scroll_end(painter.window, &place.path, asked)
                });
        if was_at_end && !placed.jumped {
            handle.scroll_to_bottom();
        }
        if self.ends.is_none() {
            super::ends::not_asked(painter, place);
        }
        let ends = self
            .ends
            .as_deref()
            .and_then(|ends| super::ends::vertical(ends, &handle, painter, place, cx));
        let reach = self
            .ends
            .as_deref()
            .and_then(|ends| ends.reach_end.as_ref())
            .and_then(|reach| {
                super::reach_end::reader(
                    reach,
                    (false, true),
                    &handle,
                    super::reach_end::ContentLength::Fixed(rows_of.total(self.count)),
                    self.count,
                    painter,
                    place,
                    cx,
                )
            });
        let height = crate::zoom::unscaled(handle.bounds().size.height);
        let height = if height > 0.0 {
            height
        } else {
            FIRST_HEIGHT
        };
        if handle.offset().y != before || (to_end && self.row_height.measured()) {
            // `follow` or `scroll_end` may set `-Pixels::MAX`, which GPUI clamps
            // in prepaint; clamp here too so the bottom rows are requested now.
            let max_scroll = (pad.top + rows_of.total(self.count) + pad.bottom - height).max(0.0);
            scrolled = crate::zoom::unscaled(-handle.offset().y).clamp(0.0, max_scroll);
        }
        let shown = rows_of.shown(scrolled, height, self.count);
        let built = self.start..self.start + self.rows.len();
        moonframe_core::perf::list(
            "gpui",
            place.owner,
            &self.id,
            self.count,
            height,
            &shown,
            &built,
        );
        if let Some(window) = self.wanted(painter.window, scrolled - pad.top, height, &shown) {
            painter
                .list_requests
                .push((place.owner.to_owned(), self.id.clone(), window));
        }
        if self.row_height.measured() {
            // Scrolled as far as it goes, it stays at the end as the last
            // rows turn out taller than they were taken to be.
            let end = pad.top + rows_of.total(self.count) + pad.bottom - height;
            if end > 0.0
                && scrolled > end - 1.0
                && placed.row.is_none()
                && measured::unsure(painter.window, &place.path, &shown)
            {
                to_end = true;
                handle.scroll_to_bottom();
            }
            return self.draw_measured(
                painter,
                place,
                cx,
                &look,
                measured::Rows {
                    list: measured::Drawn::new(
                        self,
                        painter,
                        &place.path,
                        pad,
                        cx.entity().downgrade(),
                    ),
                    handle,
                    scrolled,
                    from,
                    to_end,
                    to_row: placed.row,
                },
                ends.into_iter().chain(reach).collect(),
            );
        }
        // The rows' shift in the box as it was scrolled to keep them in place;
        // not one a `scroll_to` asked for, which shows other rows.
        let shifted = if placed.jumped {
            0.0
        } else {
            crate::zoom::unscaled(-handle.offset().y).max(0.0) - pad.top - showed
        };
        // Keyed rows that went since the last frame, shrinking away, and those
        // that changed order, easing to their new places.
        let (leaving, moves) = leaving::Leaving::plan(painter, place, self, showed, shifted);
        let scrolls = !painter.spots.is_empty();
        if scrolls {
            painter.scrollers.push(handle.clone());
        }
        let rows: Vec<AnyElement> = painter.faded(look.base.opacity, |painter| {
            if !leaving.animated
                && let Some(rows) = viewport::defer(self, painter, place, cx)
            {
                return vec![rows];
            }
            #[cfg(all(test, unix, feature = "markdown"))]
            crate::e2e::list_viewport::record(self.rows.len(), self.rows.len(), false);
            let mut rows: Vec<(f32, AnyElement)> = self
                .rows
                .iter()
                .enumerate()
                .map(|(offset, node)| {
                    let index = self.start + offset;
                    let step = moves.at(offset);
                    let place = leaving::row_place(place, node, index);
                    let child = painter.moving(step.is_some(), |painter| {
                        painter.faded(step.map(|step| step.shows), |painter| {
                            node.draw(painter, &place, cx)
                        })
                    });
                    let step = step.unwrap_or(moving::REST);
                    let row = row(
                        child,
                        rows_of.top(index) + leaving.offset(index) + step.offset,
                        rows_of.height(index),
                    )
                    .when(step.shows < 1.0, |row| row.opacity(step.shows));
                    (step.offset.abs(), row.into_any_element())
                })
                .collect();
            // The row with the furthest to go passes over the others.
            rows.sort_by(|(a, _), (b, _)| a.total_cmp(b));
            let mut rows: Vec<AnyElement> = rows.into_iter().map(|(_, row)| row).collect();
            rows.extend(leaving.draw(painter, rows_of, cx));
            rows
        });
        if scrolls {
            painter.scrollers.pop();
        }
        // Where the rows sit, under the list's padding, for `range`.
        let laid = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
        let measure = self.range.is_some().then(|| {
            let laid = laid.clone();
            canvas(move |bounds, _, _| laid.set(bounds), |_, (), _, _| {})
                .absolute()
                .size_full()
        });
        let theme = cx.theme();
        let scroller = div()
            .id(place.part("scroll").id())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .arranged(
                &self.frame,
                &look.base,
                Direction::Column,
                (Space::None, Space::None),
            )
            .overflow_y_scroll()
            .track_scroll(&handle)
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .w_full()
                    .h(crate::zoom::px(rows_of.total(self.count) + leaving.extra()))
                    .children(rows)
                    .children(measure),
            )
            .children(self.range.as_ref().and_then(|range| {
                range::reader(
                    &self.id, range, &handle, laid, rows_of, self.count, painter, place, cx,
                )
            }))
            .children(ends)
            .children(reach);
        scrollbar::wrap(scroller, self, &look, &handle, place, theme)
    }
}

/// A list of rows as tall as what they hold.
trait DrawMeasured<'w> {
    fn draw_measured(
        &'w self,
        painter: &mut Painter<'w, '_>,
        place: &Place<'w>,
        cx: Cx,
        look: &Resolved,
        rows: measured::Rows,
        readers: Vec<AnyElement>,
    ) -> AnyElement;
}

impl<'w> DrawMeasured<'w> for List {
    fn draw_measured(
        &'w self,
        painter: &mut Painter<'w, '_>,
        place: &Place<'w>,
        cx: Cx,
        look: &Resolved,
        rows: measured::Rows,
        readers: Vec<AnyElement>,
    ) -> AnyElement {
        let handle = rows.handle.clone();
        let scrolls = !painter.spots.is_empty();
        if scrolls {
            painter.scrollers.push(handle.clone());
        }
        let children: Vec<AnyElement> = painter.faded(look.base.opacity, |painter| {
            self.rows
                .iter()
                .enumerate()
                .map(|(offset, node)| {
                    let place = leaving::row_place(place, node, self.start + offset);
                    node.draw(painter, &place, cx)
                })
                .collect()
        });
        if scrolls {
            painter.scrollers.pop();
        }
        let gap = self.frame.gap.map(Space::pixels).or(look.base.gap);
        let (body, laid) = measured::body(self, gap.unwrap_or_default(), children);
        // Where the rows sit, under the list's padding, for `range`.
        let sits = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
        let range = self.range.as_ref().and_then(|range| {
            range::reader(
                &self.id,
                range,
                &handle,
                sits.clone(),
                &self.row_height,
                self.count,
                painter,
                place,
                cx,
            )
        });
        let measure = range.is_some().then(|| {
            canvas(move |bounds, _, _| sits.set(bounds), |_, (), _, _| {})
                .absolute()
                .size_full()
        });
        let scroller = div()
            .id(place.part("scroll").id())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .arranged(
                &self.frame,
                &look.base,
                Direction::Column,
                (Space::None, Space::None),
            )
            // Between the rows, not around the readers under them.
            .gap_0()
            .overflow_y_scroll()
            .track_scroll(&handle)
            .child(body.relative().children(measure))
            .children(range)
            .children(readers);
        let list = scrollbar::wrap(scroller, self, look, &handle, place, cx.theme());
        measured::wrap(list, rows, laid)
    }
}

#[cfg(test)]
mod tests {
    use moonframe_core::ListWindow;

    #[test]
    fn a_window_stops_at_the_last_row() {
        let window = ListWindow { start: 90, len: 40 };
        assert_eq!(window.range(100), 90..100);
        assert_eq!(window.range(50), 50..50);
        let huge = ListWindow {
            start: 0,
            len: usize::MAX,
        };
        assert_eq!(huge.range(5000).len(), ListWindow::MAX);
    }
}
