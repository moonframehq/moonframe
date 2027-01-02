//! Lazy UTF-8 scrollback. No whole-file read, line index or mapped pages.
//! A block starts just after a nearby newline. Very long lines get an extra
//! break at a UTF-8 boundary, so an unterminated line cannot defeat the bound.
use std::{
    collections::VecDeque,
    io::{self, Read, Seek, SeekFrom},
};

use {unicode_segmentation::UnicodeSegmentation, unicode_width::UnicodeWidthStr};

use super::{Move, Page};

const BLOCK: u64 = 16 * 1024;
const LOOKAHEAD: usize = 1024;
const CACHE: usize = 3;

struct Chunk {
    id: u64,
    text: String,
    // Byte offsets in sanitized text. Recompute only when the width changes.
    rows: Vec<usize>,
    width: usize,
}

impl Chunk {
    fn wrap(&mut self, width: usize) {
        if width == self.width {
            return;
        }
        self.width = width;
        self.rows.clear();
        let mut offset = 0;
        for line in self.text.split_inclusive('\n') {
            self.rows.push(offset);
            let content = line.strip_suffix('\n').unwrap_or(line);
            if content.is_ascii() {
                self.rows
                    .extend((width..content.len()).step_by(width).map(|i| offset + i));
            } else {
                let mut used = 0;
                for (i, glyph) in content.grapheme_indices(true) {
                    let cells = glyph.width();
                    if used + cells > width {
                        self.rows.push(offset + i);
                        used = 0;
                    }
                    used += cells;
                }
            }
            offset += line.len();
        }
    }

    fn row(&self, index: usize) -> &str {
        let end = self.rows.get(index + 1).copied().unwrap_or(self.text.len());
        self.text[self.rows[index]..end].trim_end_matches('\n')
    }
}

#[derive(Clone, Copy, Default)]
struct Anchor {
    id: u64,
    offset: usize,
}

pub(super) struct Pager<R> {
    input: R,
    length: u64,
    last: u64,
    chunks: VecDeque<Chunk>,
    top: Anchor,
    tail: bool,
}

impl<R: Read + Seek> Pager<R> {
    pub(super) fn new(mut input: R) -> io::Result<Self> {
        let length = input.seek(SeekFrom::End(0))?;
        let mut pager = Self {
            input,
            length,
            last: length.saturating_sub(1) / BLOCK,
            chunks: VecDeque::new(),
            top: Anchor::default(),
            tail: true,
        };
        if pager.last > 0 && pager.boundary(pager.last)? == length {
            pager.last -= 1;
        }
        Ok(pager)
    }

    fn boundary(&mut self, id: u64) -> io::Result<u64> {
        let pos = id * BLOCK;
        if pos == 0 || pos >= self.length {
            return Ok(pos.min(self.length));
        }
        self.input.seek(SeekFrom::Start(pos - 1))?;
        let mut sample = [0; LOOKAHEAD + 1];
        let n = (self.length - pos + 1).min(sample.len() as u64) as usize;
        self.input.read_exact(&mut sample[..n])?;
        let shift = sample[..n]
            .iter()
            .position(|&b| b == b'\n')
            .unwrap_or_else(|| {
                sample[1..n]
                    .iter()
                    .take_while(|&&b| b & 0xc0 == 0x80)
                    .count()
            });
        Ok(pos + shift as u64)
    }

    fn chunk(&mut self, id: u64, width: usize) -> io::Result<&Chunk> {
        let mut chunk = if let Some(i) = self.chunks.iter().position(|c| c.id == id) {
            self.chunks.remove(i).unwrap()
        } else {
            let start = self.boundary(id)?;
            let end = self.boundary(id + 1)?;
            let mut bytes = vec![0; (end - start) as usize];
            self.input.seek(SeekFrom::Start(start))?;
            self.input.read_exact(&mut bytes)?;
            let mut text = String::from_utf8(bytes).map_err(io::Error::other)?;
            if text.contains(|ch: char| ch.is_control() && ch != '\n') {
                text = text
                    .replace("\r\n", "\n")
                    .replace(|ch: char| ch.is_control() && ch != '\n', " ");
            }
            Chunk {
                id,
                text,
                rows: Vec::new(),
                width: 0,
            }
        };
        chunk.wrap(width);
        self.chunks.push_front(chunk);
        self.chunks.truncate(CACHE);
        Ok(&self.chunks[0])
    }

    fn shift(&mut self, anchor: Anchor, mut delta: isize, width: usize) -> io::Result<Anchor> {
        let mut id = anchor.id;
        let last = self.last;
        let mut pos = self
            .chunk(id, width)?
            .rows
            .partition_point(|&i| i <= anchor.offset)
            .saturating_sub(1) as isize;
        loop {
            let chunk = self.chunk(id, width)?;
            let len = chunk.rows.len() as isize;
            pos = pos.saturating_add(delta);
            if pos < 0 && id > 0 {
                id -= 1;
                delta = pos;
                pos = self.chunk(id, width)?.rows.len() as isize;
            } else if pos >= len && id < last {
                id += 1;
                delta = pos - len;
                pos = 0;
            } else {
                let row = pos.clamp(0, (len - 1).max(0)) as usize;
                return Ok(Anchor {
                    id,
                    offset: chunk.rows.get(row).copied().unwrap_or(0),
                });
            }
        }
    }

    pub(super) fn page(&mut self, movement: Move, width: usize, height: usize) -> io::Result<Page> {
        let last = self.last;
        let end = Anchor {
            id: last,
            offset: usize::MAX,
        };
        let height = height.max(1);
        let width = width.max(2);
        let bottom = |this: &mut Self| this.shift(end, -(height as isize - 1), width);
        self.top = match movement {
            Move::Start => Anchor::default(),
            Move::End => bottom(self)?,
            Move::Rows(n) => {
                let base = if self.tail {
                    bottom(self)?
                } else {
                    self.top
                };
                self.shift(base, n, width)?
            },
        };
        let mut lines = Vec::with_capacity(height);
        let mut id = self.top.id;
        let mut at_end = self.length == 0;
        while id <= last && lines.len() < height {
            let offset = if id == self.top.id {
                self.top.offset
            } else {
                0
            };
            let chunk = self.chunk(id, width)?;
            let first = chunk
                .rows
                .partition_point(|&i| i <= offset)
                .saturating_sub(1);
            for i in first..chunk.rows.len() {
                lines.push(chunk.row(i).to_owned());
                at_end = id == last && i + 1 == chunk.rows.len();
                if lines.len() == height {
                    break;
                }
            }
            id += 1;
        }
        if lines.len() < height && (self.top.id != 0 || self.top.offset != 0) {
            let full = bottom(self)?;
            if (full.id, full.offset) != (self.top.id, self.top.offset) {
                return self.page(Move::End, width, height);
            }
        }
        self.tail = at_end;
        Ok(Page {
            lines,
            start: self.top.id == 0 && self.top.offset == 0,
            end: self.tail,
        })
    }
}

#[cfg(test)]
mod tests {
    use {super::*, std::io::Cursor};

    fn pager(text: &str) -> Pager<Cursor<&[u8]>> {
        Pager::new(Cursor::new(text.as_bytes())).unwrap()
    }

    #[test]
    fn cross_many_chunks_in_both_directions() {
        let data = (0..12000)
            .map(|n| format!("line {n:05} 東京\n"))
            .collect::<String>();
        let mut p = pager(&data);
        let mut top = 0;
        p.page(Move::Start, 30, 23).unwrap();
        for delta in [22, -22, 1, 19, -7]
            .into_iter()
            .flat_map(|d| std::iter::repeat_n(d, 600))
        {
            top = (top + delta).clamp(0, 12000 - 23);
            let page = p.page(Move::Rows(delta), 30, 23).unwrap();
            assert_eq!(page.start, top == 0);
            assert_eq!(page.end, top == 12000 - 23);
            for (i, line) in page.lines.iter().enumerate() {
                assert_eq!(line, &format!("line {:05} 東京", top + i as isize));
            }
            assert_eq!(page.lines.len(), 23);
            assert!(p.chunks.len() <= CACHE);
        }
    }

    #[test]
    fn tail_reads_only_local_blocks_and_a_short_read_is_an_error() {
        let bytes = "row\n".repeat(500_000);
        let mut p = pager(&bytes);
        let page = p.page(Move::End, 80, 25).unwrap();
        assert!(page.end);
        assert_eq!(p.chunks.len(), 1);
        assert_eq!(p.chunks.front().unwrap().id, p.last);
        p.input = Cursor::new(&[]);
        assert!(p.page(Move::Start, 80, 25).is_err());
        assert!(
            Pager::new(Cursor::new([0xff]))
                .unwrap()
                .page(Move::Start, 80, 25)
                .is_err()
        );
    }

    #[test]
    fn resize_preserves_anchor_and_follows_tail() {
        let mut p = pager("head\n0123456789abcdef\nthree\nfour\nfive\nsix");
        p.page(Move::Start, 4, 2).unwrap();
        assert_eq!(p.page(Move::Rows(3), 4, 2).unwrap().lines, ["89ab", "cdef"]);
        assert_eq!(p.page(Move::Rows(0), 8, 2).unwrap().lines, [
            "89abcdef", "three"
        ]);
        assert_eq!(p.page(Move::End, 8, 2).unwrap().lines, ["five", "six"]);
        assert_eq!(p.page(Move::Rows(0), 9, 3).unwrap().lines, [
            "four", "five", "six"
        ]);
    }

    #[test]
    fn empty_blank_controls_and_graphemes() {
        assert!(pager("").page(Move::Start, 4, 10).unwrap().lines.is_empty());
        let mut p = pager("a\r\n\n東👩‍💻a\u{0301}\n\x1b[2J");
        assert_eq!(p.page(Move::Start, 4, 10).unwrap().lines, [
            "a",
            "",
            "東👩‍💻",
            "a\u{0301}",
            " [2J"
        ]);
    }

    #[test]
    fn long_unterminated_utf8_line_and_last_newline_keep_every_character() {
        for tail in ["", "\n"] {
            let text = format!("{}{}", "東あい文abc".repeat(9000), tail);
            let mut p = pager(&text);
            let mut result = String::new();
            let mut page = p.page(Move::Start, 82, 37).unwrap();
            while !page.end {
                result.push_str(&page.lines.concat());
                page = p.page(Move::Rows(37), 82, 37).unwrap();
            }
            let remaining = text.trim_end().strip_prefix(&result).unwrap();
            assert!(page.lines.concat().ends_with(remaining));
            assert!(p.chunks.len() <= CACHE);
        }
        let data = "x\n".repeat(BLOCK as usize / 2 + 10);
        assert_eq!(pager(&data).page(Move::End, 80, 8).unwrap().lines.len(), 8);
    }
}
