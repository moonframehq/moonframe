//! Drafts and model filters have independent cursors with identical editing keys.
use {
    super::{Chat, Notice},
    ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    unicode_segmentation::{GraphemeCursor, UnicodeSegmentation},
};

/// A byte offset at a grapheme boundary. None follows the end of the text.
#[derive(Default)]
pub(super) struct Cursor(Option<usize>);

fn previous(text: &str) -> usize {
    text.grapheme_indices(true)
        .next_back()
        .map_or(0, |(i, _)| i)
}

impl Cursor {
    pub(super) fn at(&self, text: &str) -> usize {
        self.0.unwrap_or(text.len())
    }

    fn replace(&mut self, text: &mut String, range: std::ops::Range<usize>, value: &str) -> bool {
        if value.is_empty() && range.is_empty() {
            return false;
        }
        let pos = range.start + value.len();
        text.replace_range(range, value);
        // Pasting or deleting can join graphemes across the splice.
        let mut cursor = GraphemeCursor::new(pos, text.len(), true);
        self.0 = if pos == text.len() {
            None
        } else if cursor.is_boundary(text, 0) == Ok(true) {
            Some(pos)
        } else {
            cursor.next_boundary(text, 0).ok().flatten()
        };
        true
    }

    pub(super) fn edit(&mut self, text: &mut String, value: Option<&str>) -> bool {
        let at = self.at(text);
        match value {
            Some(value) => self.replace(text, at..at, value),
            None => self.replace(text, previous(&text[..at])..at, ""),
        }
    }

    pub(super) fn key(&mut self, text: &mut String, key: KeyEvent) -> Option<bool> {
        use KeyCode::*;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let at = self.at(text);
        let next = || at + text[at..].graphemes(true).next().map_or(0, str::len);
        let dest = match key.code {
            Left => previous(&text[..at]),
            Right => next(),
            Home => 0,
            End => text.len(),
            Char('a') if ctrl => 0,
            Char('e') if ctrl => text.len(),
            Delete => return Some(self.replace(text, at..next(), "")),
            Char('u') if ctrl => return Some(self.replace(text, 0..text.len(), "")),
            Char('w') if ctrl => {
                let start = text[..at]
                    .grapheme_indices(true)
                    .rev()
                    .skip_while(|(_, g)| g.trim().is_empty())
                    .take_while(|(_, g)| !g.trim().is_empty())
                    .last()
                    .map_or(0, |(i, _)| i);
                return Some(self.replace(text, start..at, ""));
            },
            _ => return None,
        };
        self.0 = (dest < text.len()).then_some(dest);
        Some(at != dest)
    }
}

impl Chat {
    pub fn cursor(&self, draft: &str) -> usize {
        self.cursor.at(draft)
    }

    fn edited(&mut self) {
        self.command_index = 0;
        self.notice = None;
    }

    pub fn edit(&mut self, draft: &mut String, text: Option<&str>) -> bool {
        if self.help {
            return false;
        }
        if self.models.picker.is_some() {
            return self.models.edit(text);
        }
        if let Some(value) = text {
            let warning = if draft.len() + value.len() > 64 * 1024 {
                Some("64 KiB limit · edit before sending")
            } else if value
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            {
                Some("Control code · edit before sending")
            } else {
                None
            };
            if let Some(warning) = warning {
                let warning = Notice::RejectedPaste(warning);
                return self.notice.replace(warning) != Some(warning);
            }
        }
        if !self.cursor.edit(draft, text) {
            return text.is_none() && draft.is_empty() && self.notice.take().is_some();
        }
        self.edited();
        true
    }

    pub fn edit_key(&mut self, draft: &mut String, key: KeyEvent) -> Option<bool> {
        if matches!(key.code, KeyCode::Home | KeyCode::End)
            && (draft.is_empty() || self.scroll != 0)
        {
            return None;
        }
        let len = draft.len();
        let changed = self.cursor.key(draft, key)?;
        if draft.len() != len {
            self.edited();
        }
        Some(changed || (draft.is_empty() && self.notice.take().is_some()))
    }
}
