//! Avoid rescanning a whole reply while Moonkit is gathering a short paragraph.

use moonkit_voice::{GATHER, LONGEST};

/// Stream one reply as successive snapshots, including edits to earlier text.
#[derive(Debug, Default)]
pub struct SpeechChunks {
    inner: moonkit_voice::SpeechChunks,
    started: bool,
    // Bounds on Moonkit's private cursor, in characters. Never retain the reply.
    earliest: usize,
    latest: usize,
}

impl SpeechChunks {
    /// Replace spoken web addresses with these words.
    #[must_use]
    pub fn with_link_words(mut self, link: impl Into<String>) -> Self {
        self.inner = self.inner.with_link_words(link);
        self
    }

    /// Return the pieces ready to speak, starting with the first sentence.
    #[must_use]
    pub fn next(&mut self, answer: &str) -> Vec<String> {
        let len = answer.chars().count();
        let earliest = self.earliest.min(len);
        let pending = len - earliest;
        let boundary = paragraph_boundary(answer, len);

        // A shorter edit can move the cursor backwards. Otherwise, after
        // the first piece, only a blank line can cut before GATHER.
        if self.started && len >= self.latest && pending < GATHER && boundary <= earliest {
            return Vec::new();
        }

        let pieces = self.inner.next(answer);
        // A normal sentence cut consumes at least GATHER characters. A
        // paragraph or a run-on can cut earlier, so use the weaker bound.
        self.earliest =
            if self.started && !pieces.is_empty() && boundary <= earliest && pending <= LONGEST {
                earliest + GATHER
            } else {
                earliest.max(boundary)
            };
        self.started |= !pieces.is_empty();
        self.latest = len;
        pieces
    }

    /// Flush all remaining text, even a partial sentence.
    #[must_use]
    pub fn finish(&mut self, answer: &str) -> Vec<String> {
        let pieces = self.inner.finish(answer);
        self.started |= !pieces.is_empty();
        self.latest = answer.chars().count();
        self.earliest = self.latest;
        pieces
    }
}

// Moonkit drains through blank lines. An edit can put the cursor between
// the newlines, so only count the first one as taken. We only need to
// detect breaks within LONGEST characters (up to four bytes each).
fn paragraph_boundary(answer: &str, len: usize) -> usize {
    let start = answer.floor_char_boundary(answer.len().saturating_sub(4 * LONGEST));
    let tail = &answer[start..];
    if !tail.as_bytes().contains(&b'\n') {
        return 0;
    }
    tail.rsplit_once("\n\n")
        .map_or(0, |(_, rest)| len - rest.chars().count() - 1)
}
