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
    /// Where `ranges` (bytes into its text) show: a box per row each
    /// covers, so a wrapped one is split. Only the lines in view are
    /// looked at, however long the text or the mark.
    pub(crate) fn mark_bounds(&self, ranges: &[Range<usize>], cx: &App) -> Vec<Bounds<Pixels>> {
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
            boxes(
                ranges,
                &shown,
                |offset| text.char_at(offset),
                |at| state.range_to_bounds(&(at..at)),
            )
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

/// The boxes `ranges` cover within `shown` (the bytes of the lines in
/// view), given the character at a byte and where the caret would stand
/// at one (`at`, a line high, `None` out of view).
fn boxes(
    ranges: &[Range<usize>],
    shown: &Range<usize>,
    char_at: impl Fn(usize) -> Option<char>,
    at: impl Fn(usize) -> Option<Bounds<Pixels>>,
) -> Vec<Bounds<Pixels>> {
    let mut found = Vec::new();
    for range in ranges {
        let (start, end) = (range.start.max(shown.start), range.end.min(shown.end));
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
        // Else row by row, from where each character in view starts.
        let mut row: Vec<Bounds<Pixels>> = Vec::new();
        let mut offset = start;
        while offset < end {
            let Some(character) = char_at(offset) else {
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
        std::cell::Cell,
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

    fn boxed(ranges: &[std::ops::Range<usize>], text: &str, shown: usize) -> Vec<Bounds<Pixels>> {
        let char_at = |offset: usize| text.get(offset..).and_then(|rest| rest.chars().next());
        boxes(ranges, &(0..shown), char_at, caret(4, 10., shown))
    }

    fn r(x: f32, y: f32, width: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(20.)))
    }

    #[test]
    fn a_mark_on_one_row_is_one_box() {
        let char_at = |_| Some('x');
        let found = boxes(&[2..5], &(0..8), char_at, caret(40, 10., 8));
        assert_eq!(found, [Bounds::new(
            point(px(20.), px(0.)),
            size(px(30.), px(20.))
        )]);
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

    #[test]
    fn a_long_mark_is_measured_only_where_it_shows() {
        let text = "x".repeat(1 << 20);
        let asked = Cell::new(0);
        let at = |offset: usize| {
            asked.set(asked.get() + 1);
            caret(4, 10., 12)(offset)
        };
        let char_at = |offset: usize| text.get(offset..).and_then(|rest| rest.chars().next());
        let found = boxes(&[0..text.len()], &(0..12), char_at, at);
        assert_eq!(found.len(), 3, "a box on each row in view");
        assert!(asked.get() < 20, "{} lookups", asked.get());
    }
}
