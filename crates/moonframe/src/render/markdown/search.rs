//! Finding text in a rendered document: plain text in, byte ranges out.

use std::ops::Range;

/// Most matches marked in one document: past this a one-letter search
/// costs more to paint than it can help.
const MOST: usize = 5000;

/// Update the previous query's ranges in place. Only pass a previous
/// snapshot when the query is unchanged. Source appends can rewrite earlier
/// blocks (references, tables, fences), so verify the *rendered* prefix.
pub(super) fn update(
    found: &mut Vec<Range<usize>>,
    previous: Option<&str>,
    text: &str,
    query: &str,
) {
    if query.is_empty() {
        found.clear();
        return;
    }
    if previous == Some(text) {
        return;
    }
    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    let start = resume(found, previous, text, needle.len());
    if found.len() == MOST {
        return;
    }
    scan(found, &text[start..], start, &needle);
}

fn resume(
    found: &mut Vec<Range<usize>>,
    previous: Option<&str>,
    text: &str,
    width: usize,
) -> usize {
    // A paragraph ends with a synthetic newline that moves on each word.
    let stable = previous.map(|old| old.strip_suffix('\n').unwrap_or(old));
    let Some(prefix) = stable.filter(|prefix| text.starts_with(prefix)) else {
        found.clear();
        return 0;
    };
    // Each original character produces at least one folded character.
    // Only the last width - 1 can start a new match across the join.
    let mut start = if width == 1 {
        prefix.len()
    } else {
        prefix
            .char_indices()
            .rev()
            .nth(width - 2)
            .map_or(0, |(at, _)| at)
    };
    // Restart outside any greedy match. Two folded matches can even
    // share a source character (İ), so rewind through the entire chain.
    while let Some(last) = found.last() {
        if last.end <= start {
            break;
        }
        start = start.min(last.start);
        found.pop();
    }
    start
}

fn scan(found: &mut Vec<Range<usize>>, text: &str, offset: usize, needle: &[char]) {
    // Each lower-cased character with the source character it came from:
    // lower-casing can change a character's length, and even their number.
    let mut folded: Vec<(char, usize, usize)> = Vec::with_capacity(text.len());
    for (start, c) in text.char_indices() {
        let start = start + offset;
        let end = start + c.len_utf8();
        folded.extend(c.to_lowercase().map(|lower| (lower, start, end)));
    }

    let mut index = 0;
    while index + needle.len() <= folded.len() && found.len() < MOST {
        let window = &folded[index..index + needle.len()];
        if window.iter().map(|(c, ..)| c).eq(needle.iter()) {
            found.push(window[0].1..window[window.len() - 1].2);
            index += needle.len();
        } else {
            index += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
        let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
        let mut found = Vec::new();
        if !needle.is_empty() {
            scan(&mut found, text, 0, &needle);
        }
        found
    }

    #[test]
    fn ignores_case_and_keeps_to_the_source_bytes() {
        let text = "Zoë and ZOË";
        let found = matches(text, "zoë");
        let words: Vec<_> = found.iter().map(|range| &text[range.clone()]).collect();
        assert_eq!(words, ["Zoë", "ZOË"]);
    }

    #[test]
    fn matches_do_not_overlap() {
        assert_eq!(matches("aaaa", "aa"), [0..2, 2..4]);
    }

    #[test]
    fn nothing_to_find_finds_nothing() {
        assert!(matches("text", "").is_empty());
        assert!(matches("text", "xyz").is_empty());
    }

    #[test]
    fn a_character_that_lower_cases_to_two_stays_whole() {
        // `İ` lower-cases to `i` and a combining dot.
        let text = "İx";
        assert_eq!(matches(text, "x").first(), Some(&(2..3)));
        assert_eq!(matches(text, "i").first(), Some(&(0..2)));
    }

    #[test]
    fn stops_at_the_limit() {
        assert_eq!(matches(&"a".repeat(MOST + 10), "a").len(), MOST);
    }

    #[test]
    fn compares_every_stream_step_with_a_fresh_search() {
        for query in [
            "",
            "aa",
            "A\n",
            "\nA",
            "Zoë",
            "i",
            "\u{307}i",
            "i\u{307}",
            "longer than the entire sample",
        ] {
            let mut found = Vec::new();
            let mut old = String::new();
            for source in ["AAAAaa\nAAAa", "Zoëİİİİi", "a\nAaZoë", ""] {
                for end in source.char_indices().map(|(i, _)| i).chain([source.len()]) {
                    let new = format!("{}\n", &source[..end]);
                    update(&mut found, Some(&old), &new, query);
                    assert_eq!(found, matches(&new, query), "{old:?} -> {new:?}, {query:?}");
                    old = new;
                }
            }
        }
    }

    #[test]
    fn a_full_result_set_can_shrink_or_change_query() {
        let old = "a".repeat(MOST + 1);
        let mut found = matches(&old, "a");
        let new = format!("{old}b");
        update(&mut found, Some(&old), &new, "a");
        assert_eq!(found, matches(&new, "a"));
        update(&mut found, None, &new, "b");
        assert_eq!(found, matches(&new, "b"));
        update(&mut found, Some(&new), "a", "b");
        assert!(found.is_empty());
    }

    #[test]
    #[ignore = "synthetic search replay, run with --ignored --nocapture"]
    fn streaming_replay() {
        use std::{hint::black_box, time::Instant};

        let mut body =
            "Heading\n\nText with Zoë, 東京 and one needle per paragraph.\n".repeat(1024);
        let snapshots: Vec<_> = (0..96)
            .map(|i| {
                body.push_str([" a", " new", " nee", "dle"][i % 4]);
                format!("{body}\n")
            })
            .collect();
        let query = "needle";
        let started = Instant::now();
        let full: Vec<_> = snapshots
            .iter()
            .map(|text| matches(black_box(text), query))
            .collect();
        let baseline = started.elapsed();
        let started = Instant::now();
        let mut found = Vec::new();
        for (i, text) in snapshots.iter().enumerate() {
            let old = i.checked_sub(1).map(|index| snapshots[index].as_str());
            update(&mut found, old, black_box(text), query);
            assert_eq!(found, full[i]);
        }
        eprintln!(
            "{} snapshots from {} bytes, full {baseline:?}, incremental {:?}",
            snapshots.len(),
            snapshots[0].len(),
            started.elapsed()
        );
    }
}
