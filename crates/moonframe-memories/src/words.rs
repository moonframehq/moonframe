//! What a memory may say, and the words a search looks for.

/// The longest memory, in bytes: a sentence or two.
pub(crate) const LONGEST: usize = 500;

/// How a secret starts, as the services that give them out write it.
const SECRETS: &[&str] = &[
    // keep-sorted start
    "-----BEGIN",
    "AIza",
    "AKIA",
    "eyJhbGciOi",
    "gho_",
    "ghp_",
    "github_pat_",
    "glpat-",
    "sk-",
    "sk_live_",
    "xoxb-",
    "xoxp-",
    // keep-sorted end
];

/// Whether `c` draws as nothing, or turns around what is beside it: an agent
/// would read what the user never saw.
fn hidden(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// `text` without what is [`hidden`], but for the joiners some scripts and
/// emoji are written with, one at a time and between two of their letters.
fn seen(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let script = |c: Option<char>| c.is_some_and(|c| !c.is_ascii() && !c.is_whitespace());
        let before = kept.chars().next_back();
        let joins = match c {
            '\u{200c}' | '\u{200d}' => {
                script(before)
                    && before.is_some_and(|c| c == '\u{fe0f}' || !hidden(c))
                    && script(chars.peek().copied())
                    && !chars.peek().copied().is_some_and(hidden)
            },
            // Draws a symbol as an emoji.
            '\u{fe0f}' => {
                script(before) && before.is_some_and(|c| !hidden(c) && !c.is_alphanumeric())
            },
            _ => false,
        };
        if joins || !hidden(c) {
            kept.push(c);
        }
    }
    kept
}

/// `text` as it is kept: on one line, as it goes in a prompt among others,
/// and only what the user sees of it.
pub(crate) fn clean(text: &str) -> Result<String, String> {
    let line = seen(text)
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if line.is_empty() {
        return Err("There is nothing to remember".to_owned());
    }
    if line.len() > LONGEST {
        return Err(format!(
            "Too long to remember: keep it to a sentence or two ({LONGEST} characters)"
        ));
    }
    if line.split([' ', '=', ':', '"', '\'', '`']).any(secret) {
        return Err("That looks like a password or a key, which is never remembered".to_owned());
    }
    Ok(line)
}

fn secret(word: &str) -> bool {
    word == "-----BEGIN"
        || SECRETS
            .iter()
            .any(|start| word.starts_with(start) && word.len() >= start.len() + 12)
}

/// `text`'s words for SQLite's full text search, all of them wanted or, with
/// `any`, one of them. They are letters and digits alone, in quotes, so none
/// is read as an operator. None without a word.
pub(crate) fn query(text: &str, any: bool) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(16)
        .map(|word| format!("\"{word}\"*"))
        .collect();
    (!words.is_empty()).then(|| {
        words.join(if any {
            " OR "
        } else {
            " "
        })
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_memory_is_one_short_line_without_a_secret() {
        assert_eq!(clean("  No\n# mushrooms\t ").unwrap(), "No # mushrooms");
        assert!(clean(" \n ").is_err());
        assert!(clean(&"a".repeat(LONGEST)).is_ok());
        assert!(clean(&"a".repeat(LONGEST + 1)).is_err());
        assert!(clean("key=ghp_0123456789abcdefghij").is_err());
        assert!(clean("-----BEGIN OPENSSH PRIVATE KEY-----").is_err());
        // A word that only starts as one does.
        assert!(clean("sk-learn is the sk- one they like").is_ok());
    }

    #[test]
    fn a_memory_says_only_what_is_seen() {
        // Tags spell words no font draws, and an override turns text around.
        assert_eq!(
            clean("Likes tea\u{e0069}\u{e0067}\u{202e} and\u{200b} milk\u{2066}").unwrap(),
            "Likes tea and milk"
        );
        assert!(clean("\u{200b}\u{e0041}").is_err());
        assert!(clean("gh\u{200b}p_0123456789abcdefghij").is_err());
        // Variation selectors after a letter carry bytes.
        assert_eq!(clean("a\u{fe0f}b\u{fe01}\u{e0101}").unwrap(), "ab");
        // Persian, and emoji, are written with joiners; a run of them is not.
        for text in ["می\u{200c}خواهم", "👩\u{200d}💻", "❤\u{fe0f}\u{200d}🔥"] {
            assert_eq!(clean(text).unwrap(), text);
        }
        assert_eq!(
            clean("👩\u{200d}\u{200d}\u{200c}💻 a\u{200d}b").unwrap(),
            "👩\u{200c}💻 ab"
        );
    }

    #[test]
    fn a_search_reads_no_operator() {
        assert_eq!(
            query("no* OR \"x", false).unwrap(),
            "\"no\"* \"OR\"* \"x\"*"
        );
        assert_eq!(query("a b", true).unwrap(), "\"a\"* OR \"b\"*");
        assert_eq!(query(" -- ", false), None);
    }
}
