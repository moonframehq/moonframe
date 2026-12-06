//! `marks` on a `ui.input`: spans of the text it holds painted under the
//! text in the `text-mark` look, as a draft marks the names it mentions.
//! The engine lays the text out; the boxes come from where it put each
//! character, one per row a mark covers, after the engine's own layout of
//! this frame (everything is laid out before anything paints).

use {
    super::Editor,
    gpui_kit::*,
    std::{iter, ops::Range},
};

impl Editor {
    /// Where `ranges` (bytes into its text) show: a box per row each
    /// covers, so a wrapped one is split; what is scrolled out of view is
    /// left out.
    pub(crate) fn mark_bounds(&self, ranges: &[Range<usize>], cx: &App) -> Vec<Bounds<Pixels>> {
        on_state!(self, |state| {
            let state = state.read(cx);
            let text = state.value();
            boxes(ranges, &text, |at| state.range_to_bounds(&(at..at)))
        })
    }
}

/// Paints the boxes `ranges` cover in `color`, under the field's text: a
/// layer to put before the editor's element in its frame.
pub(crate) fn under(editor: Editor, ranges: Vec<Range<usize>>, color: Hsla) -> impl IntoElement {
    div().absolute().inset_0().child(
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                for bounds in editor.mark_bounds(&ranges, cx) {
                    window.paint_quad(fill(bounds, color));
                }
            },
        )
        .size_full(),
    )
}

/// The boxes `ranges` cover in `text`, given where the caret would stand
/// at a byte (`at`, a line high, `None` out of view).
fn boxes(
    ranges: &[Range<usize>],
    text: &str,
    at: impl Fn(usize) -> Option<Bounds<Pixels>>,
) -> Vec<Bounds<Pixels>> {
    let mut found = Vec::new();
    for range in ranges {
        // Most marks lie on one row: their two ends say it all.
        if let (Some(start), Some(end)) = (at(range.start), at(range.end))
            && start.origin.y == end.origin.y
        {
            push(&mut found, start, end.origin.x);
            continue;
        }
        // Else row by row, from where each character starts.
        let Some(spanned) = text.get(range.clone()) else {
            continue;
        };
        let starts = spanned
            .char_indices()
            .map(|(offset, _)| range.start + offset)
            .chain(iter::once(range.end))
            .filter_map(&at);
        let mut row: Vec<Bounds<Pixels>> = Vec::new();
        for place in starts {
            if let Some(last) = row.last()
                && last.origin.y != place.origin.y
            {
                ended(&mut found, &row);
                row.clear();
            }
            row.push(place);
        }
        // The last row ends where the mark does.
        if let (Some(first), Some(last)) = (row.first(), row.last()) {
            push(&mut found, *first, last.origin.x);
        }
    }
    found
}

/// A row a mark goes on past: from its first character to the end of its
/// last, whose width the next row's start can't tell, so it is taken as
/// the row's other characters' (half a line for a row of one).
fn ended(found: &mut Vec<Bounds<Pixels>>, row: &[Bounds<Pixels>]) {
    let (Some(first), Some(last)) = (row.first(), row.last()) else {
        return;
    };
    let width = if row.len() > 1 {
        (last.origin.x - first.origin.x) / (row.len() - 1) as f32
    } else {
        first.size.height / 2.
    };
    push(found, *first, last.origin.x + width);
}

fn push(found: &mut Vec<Bounds<Pixels>>, start: Bounds<Pixels>, right: Pixels) {
    if right > start.origin.x {
        found.push(Bounds::from_corners(
            start.origin,
            point(right, start.origin.y + start.size.height),
        ));
    }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use {
        super::boxes,
        gpui_kit::{Bounds, Pixels, point, px, size},
    };

    /// A monospace layout: `width` a character, a row of `per_row`
    /// characters, 20 high.
    fn caret(per_row: usize, width: f32) -> impl Fn(usize) -> Option<Bounds<Pixels>> {
        move |at| {
            let (row, column) = (at / per_row, at % per_row);
            Some(Bounds::new(
                point(px(column as f32 * width), px(row as f32 * 20.)),
                size(px(0.), px(20.)),
            ))
        }
    }

    #[test]
    fn a_mark_on_one_row_is_one_box() {
        let found = boxes(&[2..5], "hi acme!", caret(40, 10.));
        assert_eq!(found, [Bounds::new(
            point(px(20.), px(0.)),
            size(px(30.), px(20.))
        )]);
    }

    #[test]
    fn a_wrapped_mark_is_a_box_on_each_row() {
        // Rows of 4: "abcd|efgh"; the mark is "cdef".
        let found = boxes(&[2..6], "abcdefgh", caret(4, 10.));
        assert_eq!(found, [
            Bounds::new(point(px(20.), px(0.)), size(px(20.), px(20.))),
            Bounds::new(point(px(0.), px(20.)), size(px(20.), px(20.))),
        ]);
    }

    #[test]
    fn what_is_out_of_view_is_left_out() {
        let hidden = |at: usize| caret(40, 10.)(at).filter(|_| at < 3);
        assert_eq!(boxes(&[5..7], "hello world", hidden), []);
    }
}
