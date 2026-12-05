//! A menu label as a reader sees it, so a shell row can't dress up as a
//! host row: two labels that look alike get the same skeleton, and a label
//! that mixes ASCII letters with look-alikes no table lists, or is written
//! in Latin letters alone, still passes for the host label its ASCII
//! letters spell.

use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

/// Whether a row labelled `label` would read as the host's row whose label
/// has the skeleton `host` (see [`key`]):
/// - its skeleton is `host`;
/// - it mixes ASCII letters with other letters, or its letters are all
///   Latin ones (accented, IPA, small capitals), and with each non-ASCII
///   letter taken as any letter at all it spells `host` ("Quit Ac\u{43c}e"
///   with a Cyrillic em, "\u{1eb}\u{1d1c}\u{26a}\u{1d1b} \u{1d00}\u{1d04}\u{1d0d}\u{1d07}" in small capitals). A
///   label in another script alone (Cyrillic, Greek, Han) is its own.
/// - it holds a bidirectional control, which shows its letters in another
///   order than they are written ("\u{202e}emcA tiuQ" shows "Quit Acme"),
///   and no menu row needs.
pub(super) fn passes_for(label: &str, host: &str) -> bool {
    if label.chars().any(reorders) {
        return true;
    }
    let shown = key(label);
    if shown == host {
        return true;
    }
    let ascii = shown.chars().filter(char::is_ascii_alphanumeric).count();
    let len = shown.chars().count();
    (ascii > 0 || shown.chars().all(latin))
        && ascii < len
        && len == host.chars().count()
        && shown
            .chars()
            .zip(host.chars())
            .all(|(shown, host)| !shown.is_ascii() || shown == host)
}

/// `label` as a reader takes it: only its letters and digits, lowercased,
/// with ligatures spelled out, fullwidth and mathematical forms as ASCII
/// and letters of Cyrillic, Greek and Latin that look like ASCII ones as
/// those. Spacing, punctuation, an ellipsis and characters that show
/// nothing or a speck (zero-width, control, format, marks, Hangul fillers)
/// drop out, so "check for
/// updates...", "Quit\u{200b} Acme" and "Quit A\u{441}me" (a Cyrillic es)
/// read as the host's "Check for Updates…" and "Quit Acme".
pub(super) fn key(label: &str) -> String {
    label
        .chars()
        .flat_map(|c| {
            let spelled: &[char] = match c {
                'ﬀ' => &['f', 'f'],
                'ﬁ' => &['f', 'i'],
                'ﬂ' => &['f', 'l'],
                'ﬃ' => &['f', 'f', 'i'],
                'ﬄ' => &['f', 'f', 'l'],
                'ﬅ' | 'ﬆ' => &['s', 't'],
                _ => &[],
            };
            match spelled {
                [] => vec![ascii(c)],
                spelled => spelled.to_vec(),
            }
        })
        // Lowercased before marks drop out: `İ` lowercases to `i` and a
        // combining dot.
        .flat_map(char::to_lowercase)
        .filter(|&c| shows(c))
        .collect()
}

/// Whether `c` is ASCII or a Latin letter beyond it: Latin-1, Extended A
/// to E, IPA, phonetic extensions (small capitals), Latin Extended
/// Additional.
fn latin(c: char) -> bool {
    matches!(
        c as u32,
        0x00..=0x2af | 0x1d00..=0x1dbf | 0x1e00..=0x1eff | 0x2c60..=0x2c7f | 0xa720..=0xa7ff | 0xab30..=0xab6f
    )
}

/// Whether `c` is a letter or a digit a reader sees on its own. Marks
/// (combining, enclosing, spacing: U+0345, Hebrew points, Arabic
/// harakat), which `char::is_alphanumeric` partly counts as letters but
/// show at most as a speck on the letter before, drop out, and so do the
/// Hangul fillers, letters that show nothing or a blank.
fn shows(c: char) -> bool {
    matches!(
        c.general_category_group(),
        GeneralCategoryGroup::Letter | GeneralCategoryGroup::Number
    ) && !matches!(c, '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}')
}

/// Whether `c` is a bidirectional control: marks, embeddings, overrides
/// and isolates.
fn reorders(c: char) -> bool {
    matches!(
        c,
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// The ASCII character `c` passes for, or `c` itself. Case is kept until
/// here, where it tells apart look-alikes such as Greek Ν (N) and ν (v).
fn ascii(c: char) -> char {
    let code = c as u32;
    let shifted = match code {
        // Fullwidth ASCII.
        0xff01..=0xff5e => char::from_u32(code - 0xfee0),
        // Mathematical letters: bold, italic, script, fraktur, double-struck,
        // sans-serif and monospace runs of A-Z then a-z (the gaps in them
        // are unassigned, so nothing maps wrongly).
        0x1d400..=0x1d6a3 => {
            let at = (code - 0x1d400) % 52;
            char::from_u32(if at < 26 {
                0x41 + at
            } else {
                0x61 + at - 26
            })
        },
        // Mathematical digits.
        0x1d7ce..=0x1d7ff => char::from_u32(0x30 + (code - 0x1d7ce) % 10),
        _ => None,
    };
    if let Some(shifted) = shifted {
        return shifted;
    }
    LOOK_ALIKES
        .iter()
        .find_map(|&(from, to)| (from == c).then_some(to))
        .unwrap_or(c)
}

/// Letters of other scripts that look like an ASCII one, and that one.
const LOOK_ALIKES: &[(char, char)] = &[
    // Cyrillic capitals.
    ('А', 'A'),
    ('В', 'B'),
    ('Е', 'E'),
    ('Ѕ', 'S'),
    ('І', 'I'),
    ('Ј', 'J'),
    ('К', 'K'),
    ('М', 'M'),
    ('Н', 'H'),
    ('О', 'O'),
    ('Р', 'P'),
    ('С', 'C'),
    ('Т', 'T'),
    ('Х', 'X'),
    ('У', 'Y'),
    ('Ү', 'Y'),
    ('Ӏ', 'l'),
    ('Ԛ', 'Q'),
    ('Ԝ', 'W'),
    // Cyrillic small letters.
    ('а', 'a'),
    ('е', 'e'),
    ('ѕ', 's'),
    ('і', 'i'),
    ('ј', 'j'),
    ('о', 'o'),
    ('р', 'p'),
    ('с', 'c'),
    ('х', 'x'),
    ('у', 'y'),
    ('ү', 'y'),
    ('ԁ', 'd'),
    ('һ', 'h'),
    ('ӏ', 'l'),
    ('м', 'm'),
    ('ԛ', 'q'),
    ('ԝ', 'w'),
    // Greek capitals.
    ('Α', 'A'),
    ('Β', 'B'),
    ('Ε', 'E'),
    ('Ζ', 'Z'),
    ('Η', 'H'),
    ('Ι', 'I'),
    ('Κ', 'K'),
    ('Μ', 'M'),
    ('Ν', 'N'),
    ('Ο', 'O'),
    ('Ρ', 'P'),
    ('Τ', 'T'),
    ('Υ', 'Y'),
    ('Χ', 'X'),
    // Greek small letters.
    ('α', 'a'),
    ('ι', 'i'),
    ('κ', 'k'),
    ('ν', 'v'),
    ('ο', 'o'),
    ('ρ', 'p'),
    ('υ', 'u'),
    // Latin letters that pass for plain ones.
    ('ı', 'i'),
    ('ſ', 's'),
    ('ȷ', 'j'),
    ('ɡ', 'g'),
    ('ℓ', 'l'),
    ('Ɩ', 'l'),
];

#[cfg(test)]
mod tests {
    use super::{key, passes_for};

    #[test]
    fn look_alike_labels_share_a_skeleton() {
        let host = key("Check for Updates…");
        for label in [
            "check for updates...",
            "Check for Updates\u{2026}\u{200b}",
            "Check f\u{43e}r Updates…",
            "\u{421}heck for Upd\u{430}tes…",
            "\u{1d402}heck for Updates…",
            "\u{ff23}heck for Updates…",
        ] {
            assert_eq!(key(label), host, "{label:?}");
        }
        assert_eq!(key("Quit A\u{441}me"), key("Quit Acme"));
        assert_eq!(key("\u{39d}ew Window"), key("New Window"));
    }

    #[test]
    fn mixed_scripts_and_reordering_pass_for_the_host() {
        let quit = key("Quit Acme");
        // A Cyrillic small em no table needs: the ASCII letters around it
        // still spell Quit Acme.
        assert!(passes_for("Quit Ac\u{43c}e", &quit));
        // An Armenian letter that is in no table at all.
        assert!(passes_for("Quit Ac\u{574}e", &quit));
        assert!(passes_for("\u{202e}emcA tiuQ", &quit));
        assert!(passes_for("Quit\u{2066} Acme", &key("Changelog")));
        assert!(passes_for("Check \u{fb01}rst", &key("Check first")));
        assert!(passes_for("\u{17f}low Animations", &key("Slow Animations")));
        assert!(passes_for("Developer Mode", &key("Developer Mode")));
        // Small capitals, with no ASCII letter left, and a dotted capital I.
        assert!(passes_for(
            "\u{1eb}\u{1d1c}\u{26a}\u{1d1b} \u{1d00}\u{1d04}\u{1d0d}\u{1d07}",
            &quit
        ));
        assert!(passes_for(
            "\u{1d05}\u{1d07}\u{1d20}\u{1d07}\u{29f}\u{1d0f}\u{1d18}\u{1d07}\u{280} \u{1d0d}\u{1d0f}\u{1d05}\u{1d07}",
            &key("Developer Mode")
        ));
        assert!(passes_for("Qu\u{130}t Acme", &quit));
        let updates = key("Check for Updates…");
        // Marks that show as a speck at most, Alphabetic or not.
        for mark in [
            '\u{345}', '\u{5b0}', '\u{5b1}', '\u{64b}', '\u{670}', '\u{363}', '\u{301}',
            '\u{20dd}', '\u{903}',
        ] {
            assert!(passes_for(&format!("Quit Acme{mark}"), &quit), "{mark:?}");
            assert!(
                passes_for(&format!("Check for Updates{mark}…"), &updates),
                "{mark:?}"
            );
        }
        // Hangul fillers are letters that show nothing or a blank.
        for filler in ['\u{115f}', '\u{1160}', '\u{3164}', '\u{ffa0}'] {
            assert!(passes_for(&format!("Check for Updates…{filler}"), &updates));
            assert!(passes_for(&format!("Quit{filler} Acme"), &quit));
        }
        // Another word, or a label in another script alone, is no copy.
        assert!(!passes_for("Changelog", &quit));
        assert!(!passes_for("Quit Acne", &quit));
        assert!(!passes_for("Quit Ac\u{43c}", &quit));
        assert!(!passes_for("Quitter Acme", &quit));
        // Greek alone, as long as the host label, is a label of its own.
        assert!(!passes_for(
            "\u{3b5}\u{3be}\u{3bf}\u{3b4}\u{3bf}\u{3c2}\u{3c3}\u{3c4}",
            &quit
        ));
        assert!(!passes_for(
            "\u{412}\u{44b}\u{445}\u{43e}\u{434} \u{438}\u{437} Acme",
            &quit
        ));
    }

    #[test]
    fn other_labels_keep_their_own() {
        assert_ne!(key("Changelog"), key("Check for Updates…"));
        // A word in another script is its own label.
        assert_eq!(key("Выход"), "bыxoд");
        assert_ne!(key("Выход"), key("Quit"));
    }
}
