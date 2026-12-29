//! What a release says is new, as plain lines to list: the bullets of its
//! notes, as GitHub's "Generate release notes" writes them or by hand.

use super::release::newer;

/// The most lines kept, and the longest one, in characters: a list to read
/// at a glance, whatever a release says.
const MAX_LINES: usize = 40;
const MAX_LINE: usize = 160;

/// The bullets of `body`, without the "by @someone in <link>" GitHub ends
/// each with, nor those under its "New Contributors".
pub(super) fn lines(body: &str) -> Vec<String> {
    body.lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix("* ").or(line.strip_prefix("- "))?;
            if line.starts_with('@') && line.contains(" made their first contribution in http") {
                return None;
            }
            let said = line.rfind(" by @").map_or(line, |at| {
                let (said, credit) = line.split_at(at);
                if credit.contains(" in http") {
                    said
                } else {
                    line
                }
            });
            let said = said.trim();
            if said.is_empty() {
                return None;
            }
            if said.chars().count() <= MAX_LINE {
                return Some(said.to_owned());
            }
            let cut: String = said.chars().take(MAX_LINE - 1).collect();
            Some(format!("{}…", cut.trim_end()))
        })
        .take(MAX_LINES)
        .collect()
}

/// The notes of several releases, gathered in whatever order they come.
#[derive(Default)]
pub(super) struct Notes(Vec<(String, Vec<String>)>);

impl Notes {
    pub(super) fn add(&mut self, version: &str, lines: Vec<String>) {
        if !lines.is_empty() {
            self.0.push((version.to_owned(), lines));
        }
    }

    /// All of them, the newest release's first.
    pub(super) fn newest_first(mut self) -> Vec<String> {
        self.0.sort_by(|(a, _), (b, _)| {
            if newer(a, b) {
                std::cmp::Ordering::Less
            } else if newer(b, a) {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        });
        self.0
            .into_iter()
            .flat_map(|(_, lines)| lines)
            .take(MAX_LINES)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_the_bullets_without_their_credit() {
        let body = "## What's Changed\n\
            * A map of your disk by @penso in https://github.com/o/r/pull/871\n\
            - Sort by @name in lists\n\
            \n\
            ## New Contributors\n\
            * @someone made their first contribution in https://github.com/o/r/pull/871\n\
            \n\
            **Full Changelog**: https://github.com/o/r/compare/a...b";
        assert_eq!(lines(body), [
            "A map of your disk",
            "Sort by @name in lists"
        ]);
        assert!(lines("Built on Moonframe 1.2.3.").is_empty());
    }

    #[test]
    fn it_keeps_a_list_short() {
        let long = format!("* {}", "é".repeat(500));
        assert_eq!(lines(&long)[0].chars().count(), MAX_LINE);
        assert_eq!(lines(&"* one\n".repeat(500)).len(), MAX_LINES);
    }

    #[test]
    fn the_newest_release_comes_first() {
        let mut notes = Notes::default();
        notes.add("1.9.0", vec!["b".to_owned()]);
        notes.add("1.10.0", vec!["a".to_owned()]);
        notes.add("1.8.0", vec!["c".to_owned()]);
        assert_eq!(notes.newest_first(), ["a", "b", "c"]);
    }
}
