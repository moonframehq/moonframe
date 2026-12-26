//! The LLM wiki's files and rules (VAULT.md sections 3 and 9): what an
//! agent may write, the entries it leaves in `log.md` and `index.md`, the
//! page an answer is filed back as, and the provenance each wiki page
//! carries (links to its `raw/` sources and a `checked:` date).
//!
//! Plain text in, plain text out: the provider runs these on a run's files.

use {
    crate::change::ChangeKind,
    serde::{Deserialize, Deserializer, Serialize},
    serde_json::Value,
    similar::{ChangeTag, TextDiff},
    std::fmt,
};

/// Days after which a wiki page's `checked:` date counts as stale.
pub const STALE_DAYS: i64 = 90;

/// Most lines a page's diff shows at first; the review asks for the rest
/// before it lets a run be accepted.
pub const MAX_DIFF_LINES: usize = 400;

/// Unchanged lines kept around each change in a diff.
const CONTEXT: usize = 2;

/// The longest page title, in bytes: whole questions fit, and with `.md`
/// and a number it stays within a file name's 255 bytes.
const MAX_TITLE: usize = 200;

/// Whether an agent may write `path` itself (VAULT.md section 3): the wiki,
/// its index and the briefings. The app writes the log; everything else
/// the agent proposes.
pub fn agent_writes(path: &str) -> bool {
    let under = |folder: &str| {
        path.strip_prefix(folder)
            .is_some_and(|rest| !rest.is_empty() && !rest.split('/').any(|part| part == ".."))
    };
    path == "index.md" || under("wiki/") || under(crate::briefing::FOLDER)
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

macro_rules! operations {
    ($($operation:ident = $word:literal,)+) => {
        /// What a run of the wiki loop does.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Operation {
            $(#[serde(rename = $word)] $operation,)+
            /// A word another version of the app wrote. Without this one
            /// unknown word would fail the whole runs file, and every run
            /// would be lost.
            #[default]
            #[serde(rename = "unknown", other)]
            Unknown,
        }

        impl Operation {
            /// The operation an agent may begin by this name.
            pub fn parse(word: &str) -> Option<Self> {
                match word {
                    $($word => Some(Self::$operation),)+
                    _ => None,
                }
            }

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$operation => $word,)+
                    Self::Unknown => "unknown",
                }
            }
        }
    };
}

operations! {
    // keep-sorted start
    Brief = "brief",
    Ingest = "ingest",
    Lint = "lint",
    Query = "query",
    // keep-sorted end
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One page a run touched, for its log entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Touched {
    pub path: String,
    #[serde(deserialize_with = "saved_change")]
    pub change: ChangeKind,
}

/// A saved change; a word of another version counts as a change to the
/// page, for the reason given at [`Operation::Unknown`].
fn saved_change<'de, D: Deserializer<'de>>(saved: D) -> Result<ChangeKind, D::Error> {
    Ok(match String::deserialize(saved)?.as_str() {
        "added" => ChangeKind::Added,
        "deleted" => ChangeKind::Deleted,
        _ => ChangeKind::Modified,
    })
}

/// A run's `log.md` entry: `## [day] op | title`, then the pages touched
/// and the commit, as code spans (links would keep orphans from showing).
pub fn log_entry(
    day: &str,
    op: Operation,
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
        (ChangeKind::Added, "Created"),
        (ChangeKind::Modified, "Updated"),
        (ChangeKind::Deleted, "Removed"),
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
pub fn commit_message(op: Operation, title: &str) -> String {
    format!("{op}: {}", one_line(title))
}

fn one_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(120) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}

/// "N unchanged lines", for a diff's skipped stretch.
fn unchanged(count: usize) -> String {
    if count == 1 {
        "1 unchanged line".to_string()
    } else {
        format!("{count} unchanged lines")
    }
}

/// An index line's summary of `answer`: its first sentence of prose, as
/// plain text (no lead-in label or emphasis, links as their words,
/// citations in brackets dropped).
pub fn summary_of(answer: &str) -> String {
    let prose = answer
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#') && line != &"---")
        .unwrap_or("");
    // A bold lead-in label (`**Numbering.** ...`) is no summary.
    let prose = prose
        .strip_prefix("**")
        .and_then(|after| after.split_once("**"))
        .filter(|(label, _)| label.ends_with(['.', ':']))
        .map_or(prose, |(_, rest)| rest.trim_start());
    let mut plain = String::new();
    let mut rest = prose;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("[[") {
            let end = after.find("]]").unwrap_or(after.len());
            let link = &after[..end];
            plain.push_str(link.rsplit('|').next().unwrap_or(link));
            rest = after.get(end + 2..).unwrap_or("");
        } else if rest.starts_with("([[") {
            // A citation such as `([[Page]], [[raw/Source]])`.
            let end = rest.find("]])").map_or(rest.len(), |end| end + 3);
            rest = &rest[end..];
            if plain.ends_with(' ') {
                plain.pop();
            }
        } else {
            let mut chars = rest.chars();
            let c = chars.next().unwrap_or(' ');
            if !matches!(c, '*' | '_' | '`') {
                plain.push(c);
            }
            rest = chars.as_str();
        }
    }
    let sentence = match plain.find(". ") {
        Some(end) => &plain[..=end],
        None => plain.as_str(),
    };
    one_line(sentence)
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
/// link cannot hold, at most [`MAX_TITLE`] bytes, cut between words.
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
        if !title.is_empty() && title.len() + word.len() + 1 > MAX_TITLE {
            break;
        }
        if !title.is_empty() {
            title.push(' ');
        }
        title.push_str(word);
    }
    // One word longer than that is cut where a character ends.
    let mut end = title.len().min(MAX_TITLE);
    while !title.is_char_boundary(end) {
        end -= 1;
    }
    let title = &title[..end];
    if title.trim_start_matches('.').is_empty() {
        "Answer".to_string()
    } else {
        title.to_string()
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
    // The question is the page's title: a title the answer gives itself
    // becomes a section under it.
    let answer = answer.trim();
    let body = match answer.strip_prefix("# ") {
        Some(rest) => format!("## {rest}"),
        None => answer.to_string(),
    };
    page.push_str(&format!("---\n\n# {}\n\n{body}\n", title_for(question)));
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
    diff_upto(before, after, MAX_DIFF_LINES)
}

/// [`diff`], at most `max` lines; past that, one `more` line says how many
/// were left out.
pub fn diff_upto(before: &str, after: &str, max: usize) -> Vec<Line> {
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
        if out.len() >= max {
            let rest = all.len() - at;
            out.push(Line {
                tag: "more",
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
                line: unchanged(skipped),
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
            line: unchanged(skipped),
        });
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn agents_write_the_wiki_its_index_and_log_only() {
        assert!(agent_writes("wiki/Page.md"));
        assert!(agent_writes("wiki/people/Ada.md"));
        assert!(agent_writes("index.md"));
        assert!(agent_writes("briefings/2026-12-22-sleep.html"));
        assert!(agent_writes("briefings/2026-12-22-sleep.md"));
        assert!(!agent_writes("briefings/../notes/x.md"));
        assert!(!agent_writes("log.md"));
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
    fn a_word_from_another_version_does_not_lose_the_other_runs() {
        let read: Vec<Operation> = serde_json::from_str(r#"["lint", "prune", "query"]"#).unwrap();
        assert_eq!(read, [
            Operation::Lint,
            Operation::Unknown,
            Operation::Query
        ]);
        assert_eq!(Operation::parse("unknown"), None, "nor can one be begun");
        for word in ["added", "modified", "deleted", "renamed"] {
            let page: Touched =
                serde_json::from_value(serde_json::json!({ "path": "a.md", "change": word }))
                    .unwrap();
            let kept = serde_json::json!(page.change);
            assert_eq!(
                kept,
                if word == "renamed" {
                    "modified"
                } else {
                    word
                }
            );
        }
    }

    #[test]
    fn a_log_entry_follows_the_vault_format_and_comes_out_again() {
        let pages = [
            Touched {
                path: "wiki/Rollei.md".into(),
                change: ChangeKind::Added,
            },
            Touched {
                path: "index.md".into(),
                change: ChangeKind::Modified,
            },
            Touched {
                path: "log.md".into(),
                change: ChangeKind::Modified,
            },
        ];
        let entry = log_entry(
            "2026-12-21",
            Operation::Ingest,
            "Rollei\nhistory",
            &pages,
            &["notes/Cameras.md".into()],
        );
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
        let quiet = log_entry("2026-12-21", Operation::Lint, "vault", &pages[2..], &[]);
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
        // A whole question stays whole.
        let long =
            "How is a Zettelkasten like retrieval-augmented generation, and how is it different?";
        assert_eq!(title_for(long), long.trim_end_matches('?'));
        assert!(title_for(&"é".repeat(300)).len() <= MAX_TITLE);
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

    #[test]
    fn an_answer_is_summed_up_in_plain_words() {
        let answer = "## Numbering\n\n**Numbering.** Luhmann gave every card a *unique* number ([[Niklas Luhmann]], [[raw/Zettelkasten (Wikipedia)]]). More follows.\n";
        assert_eq!(
            summary_of(answer),
            "Luhmann gave every card a unique number."
        );
        assert_eq!(
            summary_of("See [[Rollei|the maker]] for `more`"),
            "See the maker for more"
        );
        assert_eq!(unchanged(1), "1 unchanged line");
    }

    #[test]
    fn an_answer_with_its_own_title_keeps_one_title() {
        let page = answer_page("Why?", "# Because\n\nIt is so.\n", "2026-12-21");
        assert!(
            page.contains("\n# Why\n\n## Because\n\nIt is so.\n"),
            "{page}"
        );
        assert_eq!(page.matches("\n# ").count(), 1, "{page}");
    }
}
