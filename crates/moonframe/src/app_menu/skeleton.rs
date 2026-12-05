//! A menu label as a reader sees it, so a shell row can't dress up as a
//! host row: two labels that look alike get the same skeleton.

/// `label` as a reader takes it: only its letters and digits, lowercased,
/// with fullwidth and mathematical forms as ASCII and letters of Cyrillic,
/// Greek and Latin that look like ASCII ones as those. Spacing,
/// punctuation, an ellipsis and characters that show nothing (zero-width,
/// control, format) drop out, so "check for updates...", "Quit\u{200b} Acme"
/// and "Quit A\u{441}me" (a Cyrillic es) read as the host's "Check for
/// Updates…" and "Quit Acme".
pub(super) fn key(label: &str) -> String {
    label
        .chars()
        .map(ascii)
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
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
    ('ȷ', 'j'),
    ('ɡ', 'g'),
    ('ℓ', 'l'),
    ('Ɩ', 'l'),
];

#[cfg(test)]
mod tests {
    use super::key;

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
    fn other_labels_keep_their_own() {
        assert_ne!(key("Changelog"), key("Check for Updates…"));
        // A word in another script is its own label.
        assert_eq!(key("Выход"), "bыxoд");
        assert_ne!(key("Выход"), key("Quit"));
    }
}
