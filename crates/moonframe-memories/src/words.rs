//! What a memory may say.

use moonkit_memory::{has_secret, visible};

/// The longest memory, in bytes: a sentence or two.
pub(crate) const LONGEST: usize = 500;

/// `text` as it is kept: on one line, as it goes in a prompt among others,
/// and only what the user sees of it.
pub(crate) fn clean(text: &str) -> Result<String, String> {
    // `visible` drops a control character, which would join the words around it.
    let spaced = text.replace(|c: char| c.is_control() && c != '\n', " ");
    let seen = visible(&spaced);
    let line = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return Err("There is nothing to remember".to_owned());
    }
    if line.len() > LONGEST {
        return Err(format!(
            "Too long to remember: keep it to a sentence or two ({LONGEST} characters)"
        ));
    }
    // A line's end tells a value from prose, and a value may be on the next one.
    if has_secret(&seen) || has_secret(&line) {
        return Err("That looks like a password or a key, which is never remembered".to_owned());
    }
    Ok(line)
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
        assert!(clean("the db is postgres://app:hunter2@db.local/app").is_err());
        assert!(clean("DB_PASSWORD=correct-horse").is_err());
        assert!(clean("password: horsebattery\nfor the shop").is_err());
        assert!(clean("password:\nhunter2x").is_err());
        assert!(clean("Their password manager is Bitwarden").is_ok());
        // Words that only start as one does, or that prose puts after one.
        for text in [
            "Deploys to asia-northeast1-docker.pkg.dev/shop",
            "Grandma's secret: cinnamon",
        ] {
            assert_eq!(clean(text).unwrap(), text);
        }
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
            "👩💻 ab"
        );
        // A control character parts words, as a space does.
        assert_eq!(clean("a\rb\u{7}c\u{85}d").unwrap(), "a b c d");
    }
}
