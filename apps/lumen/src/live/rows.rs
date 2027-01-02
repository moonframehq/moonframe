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
        self.wrap_from(self.offset(self.rows() - 1), width);
    }

    fn wrap_from(&mut self, start: usize, width: usize) {
        if self.glyphs.is_empty() {
            self.breaks
                .extend((start + width..self.text.len()).step_by(width));
            return;
        }
        let mut index = self.glyphs.partition_point(|&(b, _)| (b as usize) < start);
        while let Some(&(_, cells)) = self.glyphs.get(index) {
            let limit = cells as usize + width;
            if self.cells <= limit {
                break;
            }
            // The first glyph starting beyond the edge overflows the row
            // if its predecessor was wide and crossed the edge itself.
            let next =
                index + self.glyphs[index..].partition_point(|&(_, c)| (c as usize) <= limit);
            index = (next - 1).max(index + 1);
            if let Some(&(byte, _)) = self.glyphs.get(index) {
                self.breaks.push_back(byte as usize);
            }
        }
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

    // Return the number evicted so a pinned page can tell whether it moved.
    pub fn append(&mut self, role: Role, text: &str, start: bool, width: usize) -> usize {
        let mut evicted = 0;
        for (i, part) in text.split('\n').enumerate() {
            if start || i > 0 || self.lines.is_empty() {
                self.lines.push_back(Line::new(role));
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
}
