//! The LLM wiki's files and rules (VAULT.md sections 3 and 9): what an
//! agent may write, the entries it leaves in `log.md` and `index.md`, the
//! page an answer is filed back as, and the provenance each wiki page
//! carries (links to its `raw/` sources and a `checked:` date).
//!
//! Plain text in, plain text out: the provider runs these on a run's files.

use {
    serde::Serialize,
    serde_json::Value,
    similar::{ChangeTag, TextDiff},
};

/// Days after which a wiki page's `checked:` date counts as stale.
pub const STALE_DAYS: i64 = 90;

/// Most lines a page's diff shows; the rest is summed up.
const MAX_DIFF_LINES: usize = 400;

/// Unchanged lines kept around each change in a diff.
const CONTEXT: usize = 2;

/// Longest page title made from a question.
const MAX_TITLE: usize = 80;

/// Whether an agent may write `path` itself (VAULT.md section 3): the wiki,
/// its index and its log. Everything else it proposes.
pub fn agent_writes(path: &str) -> bool {
    matches!(path, "index.md" | "log.md")
        || path
            .strip_prefix("wiki/")
            .is_some_and(|rest| !rest.is_empty() && !rest.split('/').any(|part| part == ".."))
}

/// What a page's frontmatter says of it: `owner`, and `checked`.
fn property(text: &str, key: &str) -> Option<String> {
    match crate::parse::properties(text).get(key)? {
        Value::String(value) => Some(value.trim().to_string()),
        Value::Null => None,
        other => Some(other.to_string()),
    }
}

/// Whether the page says it is a person's (`owner: human`), whatever its
/// folder.
pub fn owned_by_human(text: &str) -> bool {
    property(text, "owner").is_some_and(|owner| owner.eq_ignore_ascii_case("human"))
}

/// The page's `checked:` date, as written.
pub fn checked(text: &str) -> Option<String> {
    property(text, "checked").filter(|day| !day.is_empty())
}

/// The `raw/` sources `text` links to, as written, in order, once each:
/// `[[raw/...]]` wikilinks and `(raw/...)` markdown links, from the vault
/// root or one folder down (`../raw/`).
pub fn sources(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut add = |target: &str| {
        let target = target
            .trim()
            .trim_start_matches("../")
            .trim_start_matches('<');
        let target = target.split(['|', '#', '>']).next().unwrap_or("").trim();
        if target.starts_with("raw/") && !found.iter().any(|known| known == target) {
            found.push(target.to_string());
        }
    };
    for (index, _) in text.match_indices("[[") {
        let rest = &text[index + 2..];
        if let Some(end) = rest.find("]]") {
            add(&rest[..end]);
        }
    }
    for (index, _) in text.match_indices("](") {
        let rest = &text[index + 2..];
        if let Some(end) = rest.find(')') {
            add(&rest[..end].replace("%20", " "));
        }
    }
    found
}

/// What a run left wrong with a wiki page it wrote: no `checked:` date, or
/// no link to the `raw/` source a claim came from.
pub fn provenance_problems(path: &str, text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    if !path.starts_with("wiki/") {
        return problems;
    }
    if checked(text).is_none() {
        problems.push(format!("{path} has no `checked:` date"));
    }
    if sources(text).is_empty() {
        problems.push(format!("{path} links no raw/ source"));
    }
    problems
}

/// Whether `checked` (YYYY-MM-DD) is more than [`STALE_DAYS`] before `today`.
pub fn stale(checked: &str, today: &str) -> bool {
    match (days(checked), days(today)) {
        (Some(then), Some(now)) => now - then > STALE_DAYS,
        _ => true,
    }
}

/// Days since 1970-01-01 of a `YYYY-MM-DD` date (the civil calendar).
fn days(date: &str) -> Option<i64> {
    let mut parts = date.get(..10)?.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let year = if month <= 2 {
        year - 1
    } else {
        year
    };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    Some(era * 146_097 + of_era_days - 719_468)
}

/// One page a run touched, for its log entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Touched {
    pub path: String,
    /// `added`, `modified` or `deleted`.
    pub change: String,
}

/// A run's `log.md` entry: `## [day] op | title`, then the pages touched
/// and the commit, as code spans (links would keep orphans from showing).
pub fn log_entry(
    day: &str,
    op: &str,
    title: &str,
    pages: &[Touched],
    proposed: &[String],
) -> String {
    let title = one_line(title);
    let mut entry = format!("## [{day}] {op} | {title}\n\n");
    let list = |pages: Vec<&str>| {
        pages
            .iter()
            .map(|path| format!("`{path}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    for (change, word) in [
        ("added", "Created"),
        ("modified", "Updated"),
        ("deleted", "Removed"),
    ] {
        let paths: Vec<&str> = pages
            .iter()
            .filter(|page| page.change == change && page.path != "log.md")
            .map(|page| page.path.as_str())
            .collect();
        if !paths.is_empty() {
            entry.push_str(&format!("- {word} {}\n", list(paths)));
        }
    }
    if !proposed.is_empty() {
        let paths = proposed.iter().map(String::as_str).collect();
        entry.push_str(&format!("- Proposed changes to {}\n", list(paths)));
    }
    if pages.iter().all(|page| page.path == "log.md") && proposed.is_empty() {
        entry.push_str("- Changed nothing\n");
    }
    entry.push_str(&format!("- Commit `{}`\n", commit_message(op, &title)));
    entry
}

/// A run's commit message (VAULT.md section 9).
pub fn commit_message(op: &str, title: &str) -> String {
    format!("{op}: {}", one_line(title))
}

fn one_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(120) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}

/// `log` with `entry` added at the end, a blank line between them.
pub fn append_log(log: &str, entry: &str) -> String {
    let log = if log.trim().is_empty() {
        "# Log\n".to_string()
    } else {
        log.trim_end().to_string()
    };
    format!("{log}\n\n{}\n", entry.trim_end())
}

/// `log` without `entry` (as [`append_log`] added it), or None when it is
/// not there as written.
pub fn remove_log_entry(log: &str, entry: &str) -> Option<String> {
    let entry = entry.trim_end();
    let at = log.find(entry)?;
    let before = log[..at].trim_end();
    let after = log[at + entry.len()..].trim_start_matches('\n');
    Some(if after.is_empty() {
        format!("{before}\n")
    } else {
        format!("{before}\n\n{after}")
    })
}

/// `index` with `- [[title]]: summary` under `## section` (made at the end
/// when missing); unchanged when the page is listed already.
pub fn index_with(index: &str, section: &str, title: &str, summary: &str) -> String {
    let link = format!("[[{title}]]");
    if index.contains(&link) {
        return index.to_string();
    }
    let line = format!("- {link}: {}", one_line(summary));
    let heading = format!("## {section}");
    let mut lines: Vec<&str> = index.lines().collect();
    let Some(at) = lines.iter().position(|line| line.trim() == heading) else {
        let base = if index.trim().is_empty() {
            "# Index".to_string()
        } else {
            index.trim_end().to_string()
        };
        return format!("{base}\n\n{heading}\n\n{line}\n");
    };
    // After the section's last line before the next heading.
    let mut end = at + 1;
    while end < lines.len() && !lines[end].starts_with("## ") {
        end += 1;
    }
    while end > at + 1 && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    lines.insert(end, &line);
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// A page title from `question`: its words, without what a file name or a
/// link cannot hold, at most [`MAX_TITLE`] characters.
pub fn title_for(question: &str) -> String {
    let cleaned: String = question
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let words = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = words.trim_end_matches(['.', '!']).trim();
    let mut title = String::new();
    for word in words.split(' ') {
        if !title.is_empty() && title.chars().count() + word.chars().count() + 1 > MAX_TITLE {
            break;
        }
        if !title.is_empty() {
            title.push(' ');
        }
        title.push_str(word);
    }
    let title: String = title.chars().take(MAX_TITLE).collect();
    if title.trim_start_matches('.').is_empty() {
        "Answer".to_string()
    } else {
        title
    }
}

/// An answer filed back as a wiki page: `type: answer`, the question, the
/// day, `checked:` that day, and the `raw/` sources the answer links.
pub fn answer_page(question: &str, answer: &str, day: &str) -> String {
    let quoted = |text: &str| Value::String(one_line(text)).to_string();
    let mut page = format!(
        "---\ntype: answer\nquestion: {}\ncreated: {day}\nchecked: {day}\n",
        quoted(question)
    );
    let found = sources(answer);
    if !found.is_empty() {
        page.push_str("sources:\n");
        for source in found {
            page.push_str(&format!("  - {}\n", quoted(&format!("[[{source}]]"))));
        }
    }
    page.push_str(&format!(
        "---\n\n# {}\n\n{}\n",
        title_for(question),
        answer.trim()
    ));
    page
}

/// One line of a diff: `equal`, `insert`, `delete`, or `skip` (unchanged
/// lines left out, `line` saying how many).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    pub tag: &'static str,
    pub line: String,
}

/// What changed from `before` to `after`, line by line, with [`CONTEXT`]
/// unchanged lines around each change and at most [`MAX_DIFF_LINES`].
pub fn diff(before: &str, after: &str) -> Vec<Line> {
    let text = TextDiff::from_lines(before, after);
    let all: Vec<(ChangeTag, String)> = text
        .iter_all_changes()
        .map(|change| {
            (
                change.tag(),
                change.value().trim_end_matches(['\n', '\r']).to_string(),
            )
        })
        .collect();
    let near = |at: usize| {
        let from = at.saturating_sub(CONTEXT);
        let to = (at + CONTEXT + 1).min(all.len());
        all[from..to]
            .iter()
            .any(|(tag, _)| *tag != ChangeTag::Equal)
    };
    let mut out = Vec::new();
    let mut skipped = 0;
    for (at, (tag, line)) in all.iter().enumerate() {
        if out.len() >= MAX_DIFF_LINES {
            let rest = all.len() - at;
            out.push(Line {
                tag: "skip",
                line: format!("{rest} more lines"),
            });
            return out;
        }
        if *tag == ChangeTag::Equal && !near(at) {
            skipped += 1;
            continue;
        }
        if skipped > 0 {
            out.push(Line {
                tag: "skip",
                line: format!("{skipped} unchanged lines"),
            });
            skipped = 0;
        }
        let tag = match tag {
            ChangeTag::Equal => "equal",
            ChangeTag::Insert => "insert",
            ChangeTag::Delete => "delete",
        };
        out.push(Line {
            tag,
            line: line.clone(),
        });
    }
    if skipped > 0 {
        out.push(Line {
            tag: "skip",
            line: format!("{skipped} unchanged lines"),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_write_the_wiki_its_index_and_log_only() {
        assert!(agent_writes("wiki/Page.md"));
        assert!(agent_writes("wiki/people/Ada.md"));
        assert!(agent_writes("index.md"));
        assert!(agent_writes("log.md"));
        assert!(!agent_writes("wiki/"));
        assert!(!agent_writes("wiki/../notes/x.md"));
        assert!(!agent_writes("notes/Mine.md"));
        assert!(!agent_writes("raw/Source.md"));
        assert!(!agent_writes("inbox.md"));
    }

    #[test]
    fn provenance_is_read_from_the_page() {
        let page = "---\nchecked: 2026-12-01\nowner: human\n---\n# Rollei\n\nTLR since 1929 ([[raw/Rollei history|history]]). See [the manual](../raw/Rollei%20manual.md) and [[raw/Rollei history]].\n";
        assert_eq!(checked(page).as_deref(), Some("2026-12-01"));
        assert!(owned_by_human(page));
        assert_eq!(sources(page), [
            "raw/Rollei history",
            "raw/Rollei manual.md"
        ]);
        assert!(provenance_problems("wiki/Rollei.md", page).is_empty());
        let bare = "# Rollei\n\nA camera, see [[Hasselblad]].\n";
        assert_eq!(provenance_problems("wiki/Rollei.md", bare).len(), 2);
        assert!(provenance_problems("index.md", bare).is_empty());
        assert!(!owned_by_human(bare));
    }

    #[test]
    fn a_check_ages_into_stale() {
        assert!(!stale("2026-12-01", "2026-12-21"));
        assert!(!stale("2026-09-22", "2026-12-21"));
        assert!(stale("2026-09-21", "2026-12-21"));
        assert!(stale("someday", "2026-12-21"));
        assert_eq!(days("1970-01-01"), Some(0));
        assert_eq!(days("2000-03-01"), Some(11_017));
    }

    #[test]
    fn a_log_entry_follows_the_vault_format_and_comes_out_again() {
        let pages = [
            Touched {
                path: "wiki/Rollei.md".into(),
                change: "added".into(),
            },
            Touched {
                path: "index.md".into(),
                change: "modified".into(),
            },
            Touched {
                path: "log.md".into(),
                change: "modified".into(),
            },
        ];
        let entry = log_entry("2026-12-21", "ingest", "Rollei\nhistory", &pages, &[
            "notes/Cameras.md".into(),
        ]);
        assert_eq!(
            entry,
            "## [2026-12-21] ingest | Rollei history\n\n- Created `wiki/Rollei.md`\n- Updated `index.md`\n- Proposed changes to `notes/Cameras.md`\n- Commit `ingest: Rollei history`\n"
        );
        let log = append_log(
            "# Log\n\n## [2026-12-20] lint | vault\n\n- Changed nothing\n",
            &entry,
        );
        assert!(log.ends_with(&entry));
        assert_eq!(
            remove_log_entry(&log, &entry).as_deref(),
            Some("# Log\n\n## [2026-12-20] lint | vault\n\n- Changed nothing\n")
        );
        let quiet = log_entry("2026-12-21", "lint", "vault", &pages[2..], &[]);
        assert!(quiet.contains("- Changed nothing\n"));
    }

    #[test]
    fn the_index_gains_a_line_in_its_section() {
        let index = "# Index\n\n## Concepts\n\n- [[TLR]]: twin-lens reflex\n\n## People\n\n- [[Ada]]: a person\n";
        let out = index_with(index, "Concepts", "Rollei", "a camera maker");
        assert_eq!(
            out,
            "# Index\n\n## Concepts\n\n- [[TLR]]: twin-lens reflex\n- [[Rollei]]: a camera maker\n\n## People\n\n- [[Ada]]: a person\n"
        );
        assert_eq!(index_with(&out, "Concepts", "Rollei", "again"), out);
        assert_eq!(
            index_with("", "Answers", "Why", "because"),
            "# Index\n\n## Answers\n\n- [[Why]]: because\n"
        );
    }

    #[test]
    fn an_answer_files_back_as_a_page_with_its_sources() {
        assert_eq!(
            title_for("What is a TLR? [really]/now"),
            "What is a TLR really now"
        );
        assert_eq!(title_for("???"), "Answer");
        let page = answer_page(
            "What is a \"TLR\"?",
            "Two lenses, see [[raw/Rollei history]].",
            "2026-12-21",
        );
        assert!(page.starts_with("---\ntype: answer\nquestion: \"What is a \\\"TLR\\\"?\"\ncreated: 2026-12-21\nchecked: 2026-12-21\nsources:\n  - \"[[raw/Rollei history]]\"\n---\n\n# What is a TLR\n"));
        assert!(provenance_problems("wiki/What is a TLR.md", &page).is_empty());
    }

    #[test]
    fn a_diff_keeps_context_around_changes() {
        let before = "a\nb\nc\nd\ne\nf\ng\n";
        let after = "a\nb\nc\nd\nE\nf\ng\n";
        let lines = diff(before, after);
        let tags: Vec<&str> = lines.iter().map(|line| line.tag).collect();
        assert_eq!(tags, [
            "skip", "equal", "equal", "delete", "insert", "equal", "equal"
        ]);
        assert_eq!(lines[0].line, "2 unchanged lines");
    }
}
