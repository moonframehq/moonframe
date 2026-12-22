//! Cuts an answer still arriving into pieces to read aloud, so speech starts
//! with the first sentence instead of waiting for the whole answer. The
//! first piece is one sentence, for a quick start; later ones gather
//! sentences up to a paragraph, so each request carries enough to sound
//! natural and the next downloads while one plays.

use crate::text::{LINK_WORDS, is_table_separator, speakable_in};

/// How much text, in characters, the pieces after the first gather.
pub const GATHER: usize = 220;
/// The longest a piece grows without a sentence end, as a run-on list would,
/// before it is cut at a space.
pub const LONGEST: usize = 600;

/// The pieces of one answer. Hand it the whole text so far each time.
#[derive(Debug)]
pub struct SpeechChunks {
    /// How much of the answer was handed out, in characters.
    taken: usize,
    given: usize,
    /// Whether the text taken so far ended inside a code block, which a
    /// piece cut at a blank line in it leaves open for the next.
    in_code: bool,
    link: String,
}

impl Default for SpeechChunks {
    fn default() -> Self {
        Self {
            taken: 0,
            given: 0,
            in_code: false,
            link: LINK_WORDS.to_owned(),
        }
    }
}

impl SpeechChunks {
    /// Web addresses read as `link` instead of "a link".
    pub fn with_link_words(mut self, link: impl Into<String>) -> Self {
        self.link = link.into();
        self
    }

    /// The pieces now complete in `answer`, the whole text so far. Text that
    /// replaces what was taken rather than following it goes on from where
    /// it stands, so nothing is read twice.
    pub fn next(&mut self, answer: &str) -> Vec<String> {
        let characters: Vec<char> = answer.chars().collect();
        self.taken = self.taken.min(characters.len());
        let mut pieces = Vec::new();
        while let Some(end) = self.cut(&characters, self.taken) {
            self.push(&characters[self.taken..end], &mut pieces);
            self.taken = end;
        }
        pieces
    }

    /// The rest of `answer`, now complete.
    pub fn finish(&mut self, answer: &str) -> Vec<String> {
        let mut pieces = self.next(answer);
        let characters: Vec<char> = answer.chars().collect();
        if self.taken < characters.len() {
            self.push(&characters[self.taken..], &mut pieces);
            self.taken = characters.len();
        }
        pieces
    }

    fn push(&mut self, text: &[char], pieces: &mut Vec<String>) {
        let text: String = text.iter().collect();
        let spoken = speakable_in(&text, &mut self.in_code, &self.link);
        if !spoken.is_empty() {
            pieces.push(spoken);
            self.given += 1;
        }
    }

    /// Where the piece starting at `start` ends, once it is complete.
    fn cut(&self, text: &[char], start: usize) -> Option<usize> {
        let want = if self.given == 0 {
            1
        } else {
            GATHER
        };
        let mut last_sentence = None;
        // Inside a link's `[label]` or `(target)`: no sentence ends there.
        let (mut label, mut target) = (false, false);
        // Where the last table row ended: a run-on is never cut before it.
        let mut after_table = start;
        // Whether the line before was a table row: then any line with a
        // pipe is one too.
        let mut in_table = false;
        let mut index = start;
        while index < text.len() {
            if index == 0 || text[index - 1] == '\n' {
                (label, target) = (false, false);
                // A directive line, such as `::button[Yes! Open it](url)`,
                // or a table row is read whole or not at all: no sentence
                // ends inside it, and a table is never split from its
                // header, so it is still known for one and left out.
                if opens_directive(&text[index..]) {
                    let offset = text[index..].iter().position(|c| *c == '\n')?;
                    index += offset;
                    last_sentence = Some(index);
                } else if let Some(row) = table_row(&text[index..], in_table) {
                    in_table = true;
                    match row {
                        Row::Whole(length) => {
                            index += length;
                            after_table = index;
                        },
                        Row::Arriving => return None,
                    }
                } else {
                    in_table = false;
                }
            }
            let character = text[index];
            // A blank line ends a paragraph: always a place to stop.
            if character == '\n' && text.get(index + 1) == Some(&'\n') {
                return Some(index + 2);
            }
            match character {
                '[' if !target => label = true,
                ']' if label => {
                    label = false;
                    target = text.get(index + 1) == Some(&'(');
                },
                ')' if target => target = false,
                '.' | '!' | '?' if !label && !target => {
                    let next = index + 1;
                    // A sentence ends where a space or a new line follows,
                    // not in "v1.2"; the end of the text may not be its end
                    // yet.
                    if matches!(text.get(next), Some(' ' | '\n')) {
                        last_sentence = Some(next);
                        if next - start >= want {
                            return Some(next);
                        }
                    }
                },
                _ => {},
            }
            if index - start >= LONGEST {
                if let Some(end) = last_sentence {
                    return Some(end);
                }
                let from = after_table.max(start);
                if let Some(space) = text[from..=index].iter().rposition(|c| *c == ' ')
                    && from + space > start
                {
                    return Some(from + space);
                }
                if index > after_table {
                    return Some(index);
                }
            }
            index += 1;
        }
        None
    }
}

/// A table row at the start of a line.
enum Row {
    /// Complete, this long up to its newline.
    Whole(usize),
    /// Still arriving.
    Arriving,
}

/// Whether `line` is a table row: one starting with a pipe, a complete
/// separator row (`---|:--:`), or, `in_table`, any with a pipe. Other lines
/// with a pipe are text, cut at their sentences. A row that runs past
/// [`LONGEST`] without ending is text too, so it never holds up speech.
fn table_row(line: &[char], in_table: bool) -> Option<Row> {
    let end = line.iter().take(LONGEST).position(|c| *c == '\n');
    let shown: String = line[..end.unwrap_or(line.len().min(LONGEST))]
        .iter()
        .collect();
    let row = shown.trim_start().starts_with('|')
        || (in_table && shown.contains('|'))
        || (end.is_some() && is_table_separator(&shown));
    match end {
        _ if !row => None,
        Some(length) => Some(Row::Whole(length)),
        None if line.len() < LONGEST => Some(Row::Arriving),
        None => None,
    }
}

/// Whether `line` starts with a directive: `::`, indented three spaces at
/// most.
fn opens_directive(line: &[char]) -> bool {
    let indent = line.iter().take(4).take_while(|c| **c == ' ').count();
    indent <= 3 && line[indent..].starts_with(&[':', ':'])
}
