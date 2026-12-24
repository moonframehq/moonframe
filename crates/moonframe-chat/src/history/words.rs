//! Words as the search compares them: in small letters, without accents. What
//! was said and what the user looks for are cut the same way here, so SQLite
//! is only given words, never the user's text.

use unicode_normalization::char::{decompose_canonical, is_combining_mark};

/// A word of a text: where it is, in bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Word {
    pub(super) start: usize,
    pub(super) end: usize,
}

/// Calls `each` with every word of `text` and how it is compared, until it
/// answers false.
pub(super) fn each(text: &str, mut each: impl FnMut(Word, &str) -> bool) {
    let mut plain = String::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        // A mark belongs to the letter before it.
        if !c.is_ascii() && is_combining_mark(c) && !plain.is_empty() {
            continue;
        }
        let alone = alone(c);
        if !plain.is_empty() && (alone || !c.is_alphanumeric()) {
            if !each(Word { start, end: at }, &plain) {
                return;
            }
            plain.clear();
        }
        if !c.is_alphanumeric() {
            continue;
        }
        if plain.is_empty() {
            start = at;
        }
        push(&mut plain, c);
        if alone {
            let end = at + c.len_utf8();
            if !plain.is_empty() && !each(Word { start, end }, &plain) {
                return;
            }
            plain.clear();
        }
    }
    if !plain.is_empty() {
        each(
            Word {
                start,
                end: text.len(),
            },
            &plain,
        );
    }
}

fn push(plain: &mut String, c: char) {
    if c.is_ascii() {
        plain.push(c.to_ascii_lowercase());
        return;
    }
    decompose_canonical(c, |part| {
        if !is_combining_mark(part) {
            plain.extend(part.to_lowercase().filter(|c| !is_combining_mark(*c)));
        }
    });
}

/// Chinese and Japanese put no spaces between words, so each of their
/// characters is one.
fn alone(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{3ffff}')
}

/// The words of `text`, a space between them.
pub(super) fn plain(text: &str, out: &mut String) {
    each(text, |_, word| {
        out.push_str(word);
        out.push(' ');
        true
    });
}
