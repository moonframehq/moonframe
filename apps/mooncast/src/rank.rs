//! How well a name answers what was typed: higher is better, `None` when it
//! does not at all.

use unicode_normalization::{UnicodeNormalization as _, char::is_combining_mark};

/// `text` as names are compared: lowercase, without accents or spaces around.
pub(crate) fn fold(text: &str) -> String {
    text.trim()
        .nfd()
        .filter(|letter| !is_combining_mark(*letter))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Scores an app whose name is the first of `names`, all [folded](fold) as
/// `typed` is. The others only count for how they or their words start, and
/// for less than that of any name shown: nothing on screen says why they match.
pub(crate) fn best(names: &[String], typed: &str) -> Option<u32> {
    let (name, others) = names.split_first()?;
    let others = others
        .iter()
        .filter_map(|other| score(other, typed))
        .filter(|score| *score > WITHIN)
        .map(|score| WITHIN + (score - WITHIN) / 9)
        .max();
    score(name, typed).max(others)
}

/// What a name that only holds `typed` somewhere scores at most.
const WITHIN: u32 = 500;

/// Scores `name` (lowercase) for `typed` (lowercase, trimmed, not empty).
fn score(name: &str, typed: &str) -> Option<u32> {
    if name == typed {
        return Some(1000);
    }
    if name.starts_with(typed) {
        return Some(900 - shorter(name));
    }
    let words = || {
        name.split([' ', '-', '_', '.'])
            .filter(|word| !word.is_empty())
    };
    if words().any(|word| word.starts_with(typed)) {
        return Some(750 - shorter(name));
    }
    let initials: String = words().filter_map(|word| word.chars().next()).collect();
    if typed.chars().count() > 1 && initials.starts_with(typed) {
        return Some(700 - shorter(name));
    }
    let mut asked = typed.split(' ').filter(|part| !part.is_empty());
    if typed.contains(' ') && asked.all(|part| words().any(|word| word.starts_with(part))) {
        return Some(650 - shorter(name));
    }
    if name.contains(typed) {
        return Some(WITHIN - shorter(name));
    }
    in_order(name, typed).map(|gaps| 300 - gaps.min(200))
}

/// Of two names that match alike, the shorter comes first.
fn shorter(name: &str) -> u32 {
    u32::try_from(name.chars().count())
        .unwrap_or(u32::MAX)
        .min(90)
}

/// The letters skipped to find those of `typed` in order in `name`, which
/// must start with the first.
fn in_order(name: &str, typed: &str) -> Option<u32> {
    let mut left = name.chars();
    let mut gaps = 0;
    for (at, wanted) in typed.chars().filter(|c| *c != ' ').enumerate() {
        loop {
            if left.next()? == wanted {
                break;
            }
            if at == 0 {
                return None;
            }
            gaps += 1;
        }
    }
    Some(gaps)
}

#[cfg(test)]
mod tests {
    use super::{best as best_of, fold, score};

    fn best<'a>(names: &[&'a str], typed: &str) -> Option<&'a str> {
        names
            .iter()
            .filter_map(|name| Some((score(&name.to_lowercase(), typed)?, *name)))
            .max_by_key(|(score, _)| *score)
            .map(|(_, name)| name)
    }

    #[test]
    fn the_closest_name_wins() {
        let names = [
            "System Settings",
            "Safari",
            "Visual Studio Code",
            "Xcode",
            "Notes",
        ];
        assert_eq!(best(&names, "saf"), Some("Safari"));
        assert_eq!(best(&names, "sett"), Some("System Settings"));
        assert_eq!(best(&names, "vsc"), Some("Visual Studio Code"));
        assert_eq!(best(&names, "code"), Some("Visual Studio Code"));
        assert_eq!(best(&names, "sfr"), Some("Safari"));
        assert_eq!(best(&names, "zzz"), None);
    }

    #[test]
    fn words_are_found_in_any_order() {
        assert_eq!(
            best(&["Visual Studio Code", "Xcode"], "code vis"),
            Some("Visual Studio Code")
        );
    }

    #[test]
    fn accents_and_case_do_not_matter() {
        assert_eq!(fold("  Réglages Système "), "reglages systeme");
        assert_eq!(fold("ÉCRAN"), fold("e\u{301}cran"));
    }

    #[test]
    fn a_keyword_finds_by_its_start_only() {
        let names = ["firefox", "web browser"].map(str::to_owned);
        assert!(best_of(&names, "browser") < best_of(&names, "firef"));
        assert_eq!(best_of(&names, "rowser"), None);
        // Karabiner-Elements calls itself `Settings` where no one sees.
        let hidden = ["karabiner-elements", "settings"].map(str::to_owned);
        assert!(
            best_of(&hidden, "settings") < best_of(&["system settings".to_owned()], "settings")
        );
        assert_eq!(best_of(&[], "a"), None);
    }

    #[test]
    fn a_long_name_still_scores() {
        assert!(score(&"a".repeat(5000), "a").is_some());
    }
}
