//! Store text once per logical line. Soft wraps are offsets, never strings.
//! Resizing reuses grapheme widths. Only evicted prefixes require reclamation.
use {
    super::Role, std::collections::VecDeque, unicode_segmentation::UnicodeSegmentation,
    unicode_width::UnicodeWidthStr,
};

const MAX_ROWS: usize = 8192;
const MAX_BYTES: usize = 2 << 20;

#[derive(Default)]
pub(super) struct Rows {
    lines: VecDeque<Line>,
    count: usize,
    bytes: usize,
}

struct Line {
    role: Role,
    text: String,
    // (byte offset, cell offset) for each grapheme, only for non-ASCII lines.
    glyphs: Vec<(u32, u32)>,
    cells: usize,
    start: usize,
    breaks: VecDeque<usize>,
    continued: bool,
}

impl Line {
    fn new(role: Role) -> Self {
        Self {
            role,
            text: String::new(),
            glyphs: Vec::new(),
            cells: 0,
            start: 0,
            breaks: VecDeque::new(),
            continued: false,
        }
    }

    fn rows(&self) -> usize {
        self.breaks.len() + 1
    }

    fn offset(&self, row: usize) -> usize {
        if row == 0 {
            return self.start;
        }
        self.breaks.get(row - 1).copied().unwrap_or(self.text.len())
    }

    fn append(&mut self, part: &str, width: usize) {
        if part.is_empty() {
            return;
        }
        let ascii = self.glyphs.is_empty() && part.is_ascii();
        let old_end = self.text.len();
        self.text.push_str(part);
        if ascii {
            self.cells = self.text.len();
            self.wrap_from(self.offset(self.rows() - 1), width);
            return;
        }
        // A later selector may shrink an already-wrapped glyph, so include
        // the preceding soft row when replacing the final grapheme.
        let (byte, cells) = self.glyphs.pop().unwrap_or_default();
        self.cells = cells as usize;
        for (offset, glyph) in self.text[byte as usize..].grapheme_indices(true) {
            self.glyphs.push((byte + offset as u32, self.cells as u32));
            self.cells += glyph.width();
        }
        let boundary = if byte == 0 {
            old_end.saturating_sub(1)
        } else {
            byte as usize
        };
        while self.breaks.back().is_some_and(|&b| b >= boundary) {
            self.breaks.pop_back();
        }
        // The replaced glyph may also have pushed its whole word to this row.
        self.breaks.pop_back();
        self.wrap_from(self.offset(self.rows() - 1), width);
    }

    /// Break at the last space or wide glyph that fits, and inside a word only
    /// when it fills a row. Spaces at a break hang off the end of their row.
    /// Each break depends only on text up to the glyph that overflowed, so
    /// streamed text wraps like a complete line.
    fn wrap_from(&mut self, start: usize, width: usize) {
        if self.glyphs.is_empty() {
            self.wrap_ascii(start, width);
            return;
        }
        let mut row = self.glyphs.partition_point(|&(b, _)| (b as usize) < start);
        while let Some(&(_, cells)) = self.glyphs.get(row) {
            let limit = cells as usize + width;
            if self.cells <= limit {
                break;
            }
            // The first glyph starting beyond the edge overflows the row
            // if its predecessor was wide and crossed the edge itself.
            let next = row + self.glyphs[row..].partition_point(|&(_, c)| (c as usize) <= limit);
            let over = (next - 1).max(row + 1);
            let Some(word) = (over..self.glyphs.len()).find(|&i| !self.space(i)) else {
                break;
            };
            row = if word > over {
                word
            } else {
                (row + 1..=over)
                    .rev()
                    .find(|&i| self.space(i - 1) || self.wide(i - 1) || self.wide(i))
                    .filter(|&i| (row..i).any(|i| !self.space(i)))
                    .unwrap_or(over)
            };
            self.breaks.push_back(self.glyphs[row].0 as usize);
        }
    }

    /// The same rule for text whose bytes are its cells.
    fn wrap_ascii(&mut self, mut row: usize, width: usize) {
        let text = self.text.as_bytes();
        let space = |&b: &u8| b == b' ';
        while text.len() > row + width {
            let over = row + width;
            let Some(hang) = text[over..].iter().position(|b| !space(b)) else {
                break;
            };
            row = if hang > 0 {
                over + hang
            } else {
                text[row..over]
                    .iter()
                    .rposition(space)
                    .filter(|&i| !text[row..row + i].iter().all(space))
                    .map_or(over, |i| row + i + 1)
            };
            self.breaks.push_back(row);
        }
    }

    fn space(&self, glyph: usize) -> bool {
        let start = self.glyphs[glyph].0 as usize;
        let end = self
            .glyphs
            .get(glyph + 1)
            .map_or(self.text.len(), |&(byte, _)| byte as usize);
        &self.text[start..end] == " "
    }

    fn wide(&self, glyph: usize) -> bool {
        let end = self
            .glyphs
            .get(glyph + 1)
            .map_or(self.cells, |&(_, cells)| cells as usize);
        end - self.glyphs[glyph].1 as usize > 1
    }
}

impl Rows {
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (Role, &str, bool)> {
        self.lines.iter().flat_map(|line| {
            (0..line.rows()).map(move |row| {
                (
                    line.role,
                    &line.text[line.offset(row)..line.offset(row + 1)],
                    row == 0 && !line.continued,
                )
            })
        })
    }

    /// Entries are a blank row apart, except in a run of tool calls.
    pub fn gap(&self, next: Role) -> bool {
        self.lines.back().is_some_and(|last| {
            !last.text.is_empty() && !(last.role == Role::Tool && next == Role::Tool)
        })
    }

    // Return the number evicted so a pinned page can tell whether it moved.
    pub fn append(&mut self, role: Role, text: &str, start: bool, width: usize) -> usize {
        let mut evicted = 0;
        if start && self.gap(role) {
            let mut blank = Line::new(role);
            blank.continued = true;
            self.lines.push_back(blank);
            self.count += 1;
        }
        for (i, part) in text.split('\n').enumerate() {
            if start || i > 0 || self.lines.is_empty() {
                let mut line = Line::new(role);
                // Later paragraphs belong to the entry, so they get no marker.
                line.continued = i > 0;
                self.lines.push_back(line);
                self.count += 1;
            }
            let line = self.lines.back_mut().unwrap();
            self.count -= line.rows();
            line.append(part, width);
            self.count += line.rows();
            self.bytes += part.len();
            // A single delta can contain more than a full history of newlines.
            if self.count > MAX_ROWS || self.bytes > MAX_BYTES {
                evicted += self.trim();
            }
        }
        evicted
    }

    // Keep the byte at the top of the old page on the first row of the new one.
    pub fn reflow(&mut self, width: usize, top: usize) -> usize {
        let mut old = 0;
        let mut anchor = 0;
        self.count = 0;
        for line in &mut self.lines {
            let end = old + line.rows();
            let byte = (old..end).contains(&top).then(|| line.offset(top - old));
            old = end;
            line.breaks.clear();
            line.wrap_from(line.start, width);
            if let Some(byte) = byte {
                anchor = self.count + line.breaks.partition_point(|&b| b <= byte);
            }
            self.count += line.rows();
        }
        anchor
    }

    pub fn trim(&mut self) -> usize {
        let previous = self.count;
        while self.count > MAX_ROWS || self.bytes > MAX_BYTES {
            let line = self.lines.front_mut().unwrap();
            self.count -= 1;
            if let Some(offset) = line.breaks.pop_front() {
                self.bytes -= offset - line.start;
                line.start = offset;
                line.continued = true;
            } else {
                self.bytes -= line.text.len() - line.start;
                self.lines.pop_front();
            }
        }
        // Amortize reclamation for an indefinitely streaming, unbroken line.
        if let Some(line) = self.lines.front_mut()
            && line.start > 0
            && line.start >= line.text.len() / 2
        {
            let start = std::mem::take(&mut line.start);
            line.text = line.text.split_off(start);
            for offset in &mut line.breaks {
                *offset -= start;
            }
            line.breaks.shrink_to_fit();
            if line.glyphs.is_empty() {
                line.cells -= start;
            } else {
                let first = line
                    .glyphs
                    .partition_point(|&(byte, _)| (byte as usize) < start);
                line.glyphs = line.glyphs.split_off(first);
                let skipped = line.glyphs[0].1;
                for (byte, cells) in &mut line.glyphs {
                    *byte -= start as u32;
                    *cells -= skipped;
                }
                line.cells -= skipped as usize;
            }
        }
        previous - self.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_deltas_release_evicted_rows_and_rebase_wrap_offsets() {
        let mut rows = Rows::default();
        rows.append(Role::Assistant, &"\n".repeat(MAX_ROWS * 8), true, 40);
        assert!(rows.lines.capacity() <= MAX_ROWS * 2);
        for glyph in ["x", "界"] {
            let mut rows = Rows::default();
            let text = glyph.repeat(MAX_ROWS * 8);
            rows.append(Role::Assistant, &text, true, 4);
            assert_eq!(rows.len(), MAX_ROWS);
            assert_eq!(rows.lines.front().unwrap().start, 0);
            rows.append(Role::Assistant, "!", false, 4);
            rows.reflow(32, 0);
            let retained: String = rows.iter().map(|(_, part, _)| part).collect();
            assert!(retained.ends_with('!'));
            assert_eq!(retained.width(), (MAX_ROWS - 1) * 4 + 1);
            assert!(rows.iter().all(|(_, part, _)| part.width() <= 32));
        }
    }

    fn wrapped(text: &str, width: usize) -> Vec<String> {
        let mut rows = Rows::default();
        rows.append(Role::Assistant, text, true, width);
        rows.iter().map(|(_, row, _)| row.to_owned()).collect()
    }

    #[test]
    fn breaks_between_words_and_inside_only_those_wider_than_a_row() {
        for (text, rows) in [
            ("one two three", &["one two ", "three"][..]),
            ("one twos three", &["one twos ", "three"]),
            ("one twos   three", &["one twos   ", "three"]),
            ("a abcdefghijk b", &["a ", "abcdefgh", "ijk b"]),
            ("  abcdefghijk", &["  abcdef", "ghijk"]),
            ("one two   ", &["one two   "]),
            ("café two three", &["café two ", "three"]),
            ("ab 界界界界", &["ab 界界", "界界"]),
            ("界界界 word", &["界界界 ", "word"]),
        ] {
            assert_eq!(wrapped(text, 8), rows, "{text}");
        }
    }

    #[test]
    fn any_split_and_any_resize_wrap_like_the_complete_text() {
        let parts = [
            "a",
            "word",
            " ",
            "  ",
            "longerword",
            "界",
            "e\u{301}",
            "❤",
            "\u{fe0f}",
            "👩",
            "\u{200d}",
            "💻",
            ",",
            "\u{301}",
        ];
        // A fixed linear congruential sequence keeps failures reproducible.
        let mut seed = 7u32;
        let mut pick = |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize % n
        };
        for _ in 0..3000 {
            let limit = [5, parts.len(), parts.len()][pick(3)];
            let pieces: Vec<_> = (0..pick(30) + 1).map(|_| parts[pick(limit)]).collect();
            let text = pieces.concat();
            let width = pick(12) + 4;
            let expected = wrapped(&text, width);
            let mut streamed = Rows::default();
            streamed.append(Role::Assistant, "", true, width);
            for piece in &pieces {
                streamed.append(Role::Assistant, piece, false, width);
            }
            let same = |rows: &Rows| rows.iter().map(|(_, row, _)| row).eq(&expected);
            assert!(same(&streamed), "{pieces:?} at {width}");
            assert_eq!(streamed.len(), expected.len());
            streamed.reflow(width + 9, 0);
            streamed.reflow(width, 0);
            assert!(same(&streamed), "{pieces:?} at {width}");
            assert_eq!(expected.concat(), text);
            for row in &expected {
                assert!(
                    row.trim_end_matches(' ').width() <= width,
                    "{row:?} at {width}"
                );
            }
        }
    }
}
