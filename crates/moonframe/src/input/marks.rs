//! `marks` on a `ui.input`: spans of the text it holds painted under the
//! text in the `text-mark` look, as a draft marks the names it mentions.
//! The engine lays the text out; the boxes come from where it put each
//! character, one per row a mark covers, after the engine's own layout of
//! this frame (everything is laid out before anything paints).

use {
    super::Editor,
    gpui_kit::{base::input::RopeExt as _, *},
    std::ops::Range,
};

impl Editor {
    /// Where `ranges` (bytes into its text) show within `view`, the box
    /// the field shows its text in: a box per row each covers, so a
    /// wrapped one is split. Only the lines in view are looked at, and in a
    /// long wrapped line only its rows in `view`, however long the text or
    /// the mark.
    pub(crate) fn mark_bounds(
        &self,
        ranges: &[Range<usize>],
        view: Bounds<Pixels>,
        cx: &App,
    ) -> Vec<Bounds<Pixels>> {
        on_state!(self, |state| {
            let state = state.read(cx);
            let text = state.text();
            let Some(rows) = state.visible_row_range() else {
                return Vec::new();
            };
            let lines = text.lines_len();
            let line = |row: usize| {
                if row < lines {
                    text.line_start_offset(row)
                } else {
                    text.len()
                }
            };
            let shown = line(rows.start)..line(rows.end);
            let place = Place {
                char_at: |offset| text.char_at(offset),
                boundary: |offset| text.is_char_boundary(offset),
                at: |at| state.range_to_bounds(&(at..at)),
            };
            boxes(ranges, &shown, view, &place)
        })
    }
}

/// Paints the boxes `ranges` cover in `color`, under the field's text: a
/// layer to put before the editor's element in its frame.
pub(crate) fn under(editor: Editor, ranges: Vec<Range<usize>>, color: Hsla) -> impl IntoElement {
    div().absolute().inset_0().child(
        canvas(
            |_, _, _| {},
            move |view, _, window, cx| {
                for bounds in editor.mark_bounds(&ranges, view, cx) {
                    window.paint_quad(fill(bounds, color));
                }
            },
        )
        .size_full(),
    )
}

/// What a field tells of its text: the character at a byte, whether a
/// byte starts one, and where the caret would stand at one (a line high,
/// `None` out of view).
struct Place<C, B, A> {
    char_at: C,
    boundary: B,
    at: A,
}

/// The boxes `ranges` cover within `shown` (the bytes of the lines in
/// view) and `view` (the box the text shows in).
fn boxes<C, B, A>(
    ranges: &[Range<usize>],
    shown: &Range<usize>,
    view: Bounds<Pixels>,
    place: &Place<C, B, A>,
) -> Vec<Bounds<Pixels>>
where
    C: Fn(usize) -> Option<char>,
    B: Fn(usize) -> bool,
    A: Fn(usize) -> Option<Bounds<Pixels>>,
{
    let at = &place.at;
    let mut found = Vec::new();
    for range in ranges {
        let (start, end) = (range.start.max(shown.start), range.end.min(shown.end));
        // Empty ranges are remote carets. A keystroke may have changed
        // the field since the offsets were computed.
        if range.is_empty()
            && start == end
            && (place.boundary)(start)
            && let Some(pos) = at(start)
            && pos.bottom() > view.top()
            && pos.top() < view.bottom()
        {
            push(&mut found, pos, pos.origin.x + px(2.));
        }
        if start >= end {
            continue;
        }
        // Most marks lie on one row: their two ends say it all.
        if let (Some(first), Some(last)) = (at(start), at(end))
            && first.origin.y == last.origin.y
        {
            push(&mut found, first, last.origin.x);
            continue;
        }
        // A long wrapped line is laid out whole: skip its rows above and
        // below `view`, which come in order, before walking characters.
        let above = |offset| at(offset).is_some_and(|b: Bounds<Pixels>| b.bottom() <= view.top());
        let below = |offset| at(offset).is_some_and(|b: Bounds<Pixels>| b.top() >= view.bottom());
        let start = narrowed(start, end, &place.boundary, above, true);
        let end = narrowed(start, end, &place.boundary, below, false);
        // Else row by row, from where each character in view starts.
        let mut row: Vec<Bounds<Pixels>> = Vec::new();
        let mut offset = start;
        while offset < end {
            let Some(character) = (place.char_at)(offset) else {
                break;
            };
            if let Some(place) = at(offset) {
                if let Some(last) = row.last()
                    && last.origin.y != place.origin.y
                {
                    ended(&mut found, &row);
                    row.clear();
                }
                row.push(place);
            }
            offset += character.len_utf8();
        }
        // The last row ends where the mark does, when that is on it; else
        // the mark goes on (past a wrap, or out of view).
        let closing = (end == range.end).then(|| at(end)).flatten();
        match (row.first(), row.last(), closing) {
            (Some(first), Some(last), Some(closing)) if closing.origin.y == last.origin.y => {
                push(&mut found, *first, closing.origin.x);
            },
            _ => ended(&mut found, &row),
        }
    }
    found
}

/// Halves `start..end` (both character boundaries) toward where `out`
/// (true for a prefix of it, with `from_start`, or a suffix) stops
/// holding, in a few position lookups: the new start (the last offset
/// still out, or `start`), or the new end (the first one out, or `end`).
fn narrowed(
    start: usize,
    end: usize,
    boundary: impl Fn(usize) -> bool,
    out: impl Fn(usize) -> bool,
    from_start: bool,
) -> usize {
    let (mut low, mut high) = (start, end);
    // A few bytes are left to the walk, which handles them anyway.
    while high - low > 8 {
        let mut middle = low + (high - low) / 2;
        while middle > low && !boundary(middle) {
            middle -= 1;
        }
        if middle == low {
            break;
        }
        if out(middle) == from_start {
            low = middle;
        } else {
            high = middle;
        }
    }
    if from_start {
        low
    } else {
        high
    }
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
        super::{Place, boxes},
        gpui_kit::{Bounds, Pixels, point, px, size},
        std::{cell::Cell, ops::Range},
    };

    /// A monospace layout: `width` a character, a row of `per_row`
    /// characters, 20 high; bytes from `hidden` on are out of view.
    fn caret(
        per_row: usize,
        width: f32,
        hidden: usize,
    ) -> impl Fn(usize) -> Option<Bounds<Pixels>> {
        move |at| {
            let (row, column) = (at / per_row, at % per_row);
            (at < hidden).then(|| {
                Bounds::new(
                    point(px(column as f32 * width), px(row as f32 * 20.)),
                    size(px(0.), px(20.)),
                )
            })
        }
    }

    /// A field showing rows `rows` of 20 pixels, as wide as anything.
    fn view(rows: Range<usize>) -> Bounds<Pixels> {
        Bounds::new(
            point(px(0.), px(rows.start as f32 * 20.)),
            size(px(10_000.), px(rows.len() as f32 * 20.)),
        )
    }

    /// `text` in rows of 4, 10 wide; its lines in view end at `shown`.
    fn boxed(ranges: &[Range<usize>], text: &str, shown: usize) -> Vec<Bounds<Pixels>> {
        let place = Place {
            char_at: |offset: usize| text.get(offset..).and_then(|rest| rest.chars().next()),
            boundary: |offset: usize| text.is_char_boundary(offset),
            at: caret(4, 10., shown),
        };
        boxes(ranges, &(0..shown), view(0..100), &place)
    }

    fn r(x: f32, y: f32, width: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(20.)))
    }

    #[test]
    fn a_mark_on_one_row_is_one_box() {
        assert_eq!(boxed(&[1..3], "acme", 4), [r(10., 0., 20.)]);
    }

    #[test]
    fn remote_carets_use_byte_boundaries_including_the_end_of_the_field() {
        assert_eq!(boxed(&[0..0, 1..1, 2..2, 9..9], "é", 4), [
            r(0., 0., 2.),
            r(20., 0., 2.)
        ]);
        assert_eq!(boxed(&[0..0], "", 4), [r(0., 0., 2.)]);
    }

    #[test]
    fn a_wrapped_mark_is_a_box_on_each_row() {
        // Rows of 4: "abcd|efgh"; the mark is "cdef".
        assert_eq!(boxed(&[2..6], "abcdefgh", 8), [
            r(20., 0., 20.),
            r(0., 20., 20.)
        ]);
    }

    #[test]
    fn a_mark_going_out_of_view_keeps_its_last_character_in_it() {
        // "abcd|efgh|ijkl", the last row out of view; the mark is "ghijk".
        assert_eq!(boxed(&[6..11], "abcdefghijkl", 8), [r(20., 20., 20.)]);
        // Only `h` shows: its own box, half a line wide.
        assert_eq!(boxed(&[7..11], "abcdefghijkl", 8), [r(30., 20., 10.)]);
        // Wholly out of view: nothing.
        assert!(boxed(&[9..11], "abcdefghijkl", 8).is_empty());
    }

    /// One mark over all of `text`, `rows` of it in view, `shown` the
    /// bytes of its lines in view: the boxes, and the position lookups.
    fn counted(
        text: &str,
        shown: Range<usize>,
        rows: Range<usize>,
    ) -> (Vec<Bounds<Pixels>>, usize) {
        let asked = Cell::new(0);
        let layout = caret(4, 10., usize::MAX);
        let place = Place {
            char_at: |offset: usize| text.get(offset..).and_then(|rest| rest.chars().next()),
            boundary: |offset: usize| text.is_char_boundary(offset),
            at: |offset| {
                asked.set(asked.get() + 1);
                layout(offset)
            },
        };
        let found = boxes(&[0..text.len()], &shown, view(rows), &place);
        (found, asked.get())
    }

    #[test]
    fn a_long_mark_is_measured_only_where_it_shows() {
        let text = "x".repeat(1 << 20);
        // Its lines in view are three rows.
        let (found, asked) = counted(&text, 0..12, 0..3);
        assert_eq!(found.len(), 3, "a box on each row in view");
        assert!(asked < 40, "{asked} lookups");
    }

    #[test]
    fn a_long_wrapped_line_is_measured_only_in_its_rows_in_view() {
        // One line of 1 MiB, wrapped in rows of 4, laid out whole: rows
        // 1000 to 1002 show.
        let text = "x".repeat(1 << 20);
        let (found, asked) = counted(&text, 0..text.len(), 1000..1003);
        assert!(asked < 200, "{asked} lookups");
        let rows: Vec<f32> = found.iter().map(|b| b.origin.y.into()).collect();
        assert!(
            rows.contains(&(1000. * 20.)) && rows.contains(&(1002. * 20.)),
            "{rows:?}"
        );
        assert!(
            rows.iter().all(|y| (998. * 20. ..=1004. * 20.).contains(y)),
            "{rows:?}"
        );
    }
}
