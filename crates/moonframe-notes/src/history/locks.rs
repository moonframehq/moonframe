//! History-derived authorship and locks: walks up to `LOCK_HISTORY_DEPTH`
//! commits of a note to determine who last modified each anchored block (`^id`),
//! frontmatter property, individual relation/tag list entry, and `##` section.
//!
//! No `locked:` flags are ever stored in Markdown; locks are computed purely
//! from commit authors so history and locks can never disagree.

use {
    super::{
        Authorship, ChangedBy, LinkLocks, Locks,
        log::log_path,
        repo::{blob_at, blob_fits},
    },
    crate::{Error, parse, text},
    gix::{ObjectId, Repository},
    serde_json::Value,
    similar::{Algorithm, DiffOp, capture_diff_slices_deadline},
    std::collections::{BTreeMap, BTreeSet},
};

/// Maximum number of commits inspected when computing per-node locks.
pub const LOCK_HISTORY_DEPTH: usize = 200;

/// Most text one walk parses (every version it reads, before and after), so
/// a large note saved often cannot keep the provider busy for minutes.
const MAX_WALK_BYTES: usize = 32 * 1024 * 1024;

/// Walks `path`'s commit history (following renames by `id:`) and attributes
/// every anchored block, frontmatter key, link-list entry, and `##` section.
pub(super) fn walk_authorship(
    repo: &Repository,
    path: &str,
    depth: usize,
    believes: &dyn Fn(&str) -> bool,
) -> Result<Authorship, Error> {
    let entries = log_path(repo, path, depth.min(LOCK_HISTORY_DEPTH), None)?;
    if entries.is_empty() {
        return Ok(Authorship::default());
    }

    let head_entry = &entries[0];
    let head_oid = ObjectId::from_hex(head_entry.oid.as_bytes())
        .map_err(|e| Error::Invalid(format!("oid: {e}")))?;
    let head_path = head_entry.path.as_deref().unwrap_or(path);
    let Some(head_bytes) = blob_at(repo, head_oid, head_path) else {
        return Ok(Authorship {
            partial: !blob_fits(repo, head_oid, head_path),
            ..Authorship::default()
        });
    };
    let head_text = String::from_utf8_lossy(&head_bytes);
    let current = Snapshot::of(&head_text);

    let mut authorship = Authorship {
        blocks: current.blocks.keys().map(|k| (k.clone(), None)).collect(),
        properties: current.props.keys().map(|k| (k.clone(), None)).collect(),
        entries: BTreeMap::new(),
        lists: current.link_lists.keys().cloned().collect(),
        sections: current.sections.iter().map(|s| (s.clone(), None)).collect(),
        partial: false,
        lines: line_counts(&current.lines)
            .into_iter()
            .map(|(line, copies)| (line.to_string(), vec![None; copies]))
            .collect(),
    };
    for (key, links) in &current.link_lists {
        let entry_map = authorship.entries.entry(key.clone()).or_default();
        for link in links {
            entry_map.insert(link.clone(), (None, true));
        }
    }

    // Each commit's line counts, newest first, replayed oldest first below.
    let mut steps: Vec<LineStep> = Vec::new();
    // Text read so far: past `MAX_WALK_BYTES` the walk stops, and what it
    // has not reached stays unattributed, so locked.
    let mut walked = 0_usize;
    let started = std::time::Instant::now();
    for (idx, entry) in entries.iter().enumerate() {
        if started.elapsed() > super::WALK_DEADLINE {
            authorship.partial = true;
            break;
        }
        let oid = ObjectId::from_hex(entry.oid.as_bytes())
            .map_err(|e| Error::Invalid(format!("oid: {e}")))?;
        let commit_path = entry.path.as_deref().unwrap_or(path);
        let after_text =
            blob_at(repo, oid, commit_path).map(|b| String::from_utf8_lossy(&b).into_owned());
        // What the note was just before this commit: its parent's copy, so
        // the oldest commit in view is compared with what came before it too
        // (and text older than the window stays unattributed, so locked).
        let parent_text = entry
            .parent
            .as_deref()
            .and_then(|parent| ObjectId::from_hex(parent.as_bytes()).ok())
            .and_then(|parent| blob_at(repo, parent, commit_path))
            .map(|b| String::from_utf8_lossy(&b).into_owned());
        // A version too large to read ends the walk, as running out of
        // budget does: nothing past it is judged.
        let parent_fits = entry
            .parent
            .as_deref()
            .and_then(|parent| ObjectId::from_hex(parent.as_bytes()).ok())
            .is_none_or(|parent| blob_fits(repo, parent, commit_path));
        if !blob_fits(repo, oid, commit_path) || !parent_fits {
            authorship.partial = true;
            break;
        }
        // The oldest commit in view had the note before it: history goes on
        // past the window, where removals may lie unread.
        // So did a full window whose oldest commit has a parent at all (the
        // note may have had another name before it).
        let full = entries.len() >= depth.min(LOCK_HISTORY_DEPTH);
        if idx + 1 == entries.len() && (parent_text.is_some() || (full && entry.parent.is_some())) {
            authorship.partial = true;
        }
        let before_text = match entries.get(idx + 1) {
            _ if parent_text.is_some() => parent_text,
            Some(prev) => {
                let prev_oid = ObjectId::from_hex(prev.oid.as_bytes()).ok();
                let prev_path = prev.path.as_deref().unwrap_or(commit_path);
                prev_oid
                    .and_then(|p| blob_at(repo, p, prev_path))
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
            },
            None => None,
        };

        walked += after_text.as_ref().map_or(0, String::len)
            + before_text.as_ref().map_or(0, String::len);
        if walked > MAX_WALK_BYTES {
            authorship.partial = true;
            break;
        }
        let after = after_text.as_deref().map(Snapshot::of).unwrap_or_default();
        let before = before_text.as_deref().map(Snapshot::of).unwrap_or_default();
        // A commit the app did not make is not believed: what it changed is
        // credited to no known actor, which locks it like a person's, rather
        // than passed over to whoever touched it before.
        let believed = believes(&entry.oid);
        let who = ChangedBy {
            actor: entry.actor.filter(|_| believed),
            author_name: entry.author_name.clone(),
            at_ms: entry.at_ms,
        };
        steps.push(LineStep {
            // A move takes no one's text: what it adds stays unattributed.
            by: (believed && !entry.moved).then(|| who.clone()),
            before: owned_counts(&before.lines),
            after: owned_counts(&after.lines),
        });
        // Pure rename/link-rewrite commits should not steal authorship of blocks.
        if entry.moved {
            continue;
        }

        // Blocks: first commit (newest -> oldest) that changed an anchored block owns it.
        for (id, slot) in &mut authorship.blocks {
            if slot.is_some() {
                continue;
            }
            if after.blocks.get(id) != before.blocks.get(id) {
                *slot = Some(who.clone());
            }
        }

        // Frontmatter scalar/whole properties.
        for (key, slot) in &mut authorship.properties {
            if slot.is_some() {
                continue;
            }
            if after.props.get(key) != before.props.get(key) {
                *slot = Some(who.clone());
            }
        }

        // Link-list entries: track both additions (kept) and removals (refused).
        let mut list_keys: BTreeSet<&String> = BTreeSet::new();
        list_keys.extend(after.link_lists.keys());
        list_keys.extend(before.link_lists.keys());
        for key in list_keys {
            let after_set = after.link_lists.get(key);
            let before_set = before.link_lists.get(key);
            let mut all_links: BTreeSet<&String> = BTreeSet::new();
            if let Some(s) = after_set {
                all_links.extend(s.iter());
            }
            if let Some(s) = before_set {
                all_links.extend(s.iter());
            }
            for link in all_links {
                let in_after = after_set.is_some_and(|s| s.contains(link));
                let in_before = before_set.is_some_and(|s| s.contains(link));
                if in_after == in_before {
                    continue;
                }
                let entry_map = authorship.entries.entry(key.clone()).or_default();
                match entry_map.get_mut(link) {
                    Some((slot, _)) if slot.is_none() => {
                        *slot = Some(who.clone());
                    },
                    None => {
                        // Entry was removed in this commit (not present now): record refusal.
                        entry_map.insert(link.clone(), (Some(who.clone()), false));
                    },
                    _ => {},
                }
            }
        }

        // `##` sections: first commit that introduced or renamed the section owns it.
        for (title, slot) in &mut authorship.sections {
            if slot.is_none() && count(&after.sections, title) > count(&before.sections, title) {
                *slot = Some(who.clone());
            }
        }
    }

    replay_lines(&mut authorship.lines, &steps);
    Ok(authorship)
}

impl Authorship {
    /// Distills authorship into effective locks for automated actors (`Assistant`, `Seed`).
    pub fn locks(&self) -> Locks {
        let locked = |who: &Option<ChangedBy>| match who {
            None => true,
            Some(by) => by.locks_automated(),
        };

        let blocks: Vec<String> = self
            .blocks
            .iter()
            .filter(|(_, by)| locked(by))
            .map(|(id, _)| id.clone())
            .collect();

        let list_set: BTreeSet<&str> = self
            .lists
            .iter()
            .map(String::as_str)
            .chain(self.entries.keys().map(String::as_str))
            .collect();

        let properties: Vec<String> = self
            .properties
            .iter()
            .filter(|(key, by)| !list_set.contains(key.as_str()) && locked(by))
            .map(|(key, _)| key.clone())
            .collect();

        let mut entries: BTreeMap<String, LinkLocks> = BTreeMap::new();
        for (key, links) in &self.entries {
            let mut lock = LinkLocks::default();
            for (link, (by, present)) in links {
                if !locked(by) {
                    continue;
                }
                if *present {
                    lock.kept.push(link.clone());
                } else {
                    lock.refused.push(link.clone());
                }
            }
            if !lock.kept.is_empty() || !lock.refused.is_empty() {
                entries.insert(key.clone(), lock);
            }
        }

        let sections: Vec<String> = self
            .sections
            .iter()
            .filter(|(_, by)| locked(by))
            .map(|(title, _)| title.clone())
            .collect();
        let lines: Vec<String> = self
            .lines
            .iter()
            .flat_map(|(line, copies)| {
                copies
                    .iter()
                    .filter(|by| locked(by))
                    .map(move |_| line.clone())
            })
            .collect();

        Locks {
            blocks,
            properties,
            entries,
            sections,
            lines,
            partial: self.partial,
        }
    }
}

impl Locks {
    /// Refuses an automated change of `path` from `before` to `after` that
    /// rewrites or drops what a person wrote: a locked block, property or
    /// section, a link they kept, or one they took out.
    pub fn check_edit(&self, path: &str, before: &str, after: &str) -> Result<(), Error> {
        let (old, new) = (Snapshot::of(before), Snapshot::of(after));
        let refuse = |what: String| Err(Error::Locked(format!("{what} in {path}")));
        if let Some(id) = self
            .blocks
            .iter()
            .find(|id| old.blocks.get(*id) != new.blocks.get(*id))
        {
            return refuse(format!("block ^{id}"));
        }
        if let Some(key) = self
            .properties
            .iter()
            .find(|key| old.props.get(*key) != new.props.get(*key))
        {
            return refuse(format!("property {key:?}"));
        }
        // A walk cut short never reached links a person may have removed:
        // no relation may be added then.
        if self.partial
            && let Some(key) = new.link_lists.iter().find_map(|(key, links)| {
                let had = old.link_lists.get(key);
                links
                    .iter()
                    .any(|link| !had.is_some_and(|had| had.contains(link)))
                    .then_some(key)
            })
        {
            return refuse(format!(
                "a relation added to {key:?} (its history is too long to judge)"
            ));
        }
        for (key, lock) in &self.entries {
            let has = |shot: &Snapshot, target: &str| {
                shot.link_lists
                    .get(key)
                    .is_some_and(|links| links.contains(target))
            };
            let dropped = lock.kept.iter().find(|t| has(&old, t) && !has(&new, t));
            let returned = lock.refused.iter().find(|t| !has(&old, t) && has(&new, t));
            if let Some(target) = dropped.or(returned) {
                // Which link it was stays unsaid: a removed one is the
                // person's, never told to an agent.
                let _ = target;
                return refuse(format!("a relation in {key:?}"));
            }
        }
        if let Some(title) = self
            .sections
            .iter()
            .find(|title| count(&new.sections, title) < count(&old.sections, title))
        {
            return refuse(format!("section {title:?}"));
        }
        if let Some(line) = dropped_line(&self.lines, &old.lines, &new.lines) {
            return refuse(format!("the line {line:?}"));
        }
        Ok(())
    }
}

/// Marks a plain list value apart from a link target, so `Jane` written as
/// text never stands in for `[[Jane]]` (no link target starts with it).
const PLAIN: char = '\u{1}';

/// One list item's entries: the item itself, exactly as written, and its
/// links' targets (as link keys).
fn list_entries(item: &Value) -> Vec<String> {
    let raw = match item {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    // The item's own words always count, so the text around a link (a
    // person's "[[Jane]] trusted contact") is theirs as much as the link.
    let mut entries = vec![format!("{PLAIN}{}", raw.trim())];
    let targets = parse::property_link_targets(&Value::String(raw));
    entries.extend(targets.iter().map(|target| text::key(target)));
    entries
}

/// Frontmatter `#` lines checked one by one when they are not all comments.
const MAX_COMMENT_CHECKS: usize = 32;

/// Frontmatter parsed at most over those checks together: an agent's save
/// may carry megabytes of it, each check parsing it all again.
const MAX_COMMENT_CHECK_BYTES: usize = 1024 * 1024;

/// Longest the guard spends aligning a person's lines with an edit. Past
/// it the alignment comes out coarser, giving up more of their lines, so
/// an edit is refused more, never allowed more.
const ALIGN_DEADLINE: std::time::Duration = std::time::Duration::from_millis(200);

/// The `# comment` lines of `source`'s frontmatter, which no property holds,
/// as lines a person may have written. A `#` line counts when taking it out
/// leaves every property as it was: inside a multi-line string it is part of
/// a value (locked with it). Only the frontmatter is parsed: once with every
/// `#` line out, which settles the usual case where all are comments, else
/// once per line for the first few, the rest counted as comments (kept).
fn frontmatter_comments(source: &str) -> Vec<(String, bool)> {
    let front = &source[..parse::body_start(source)];
    let mut candidates: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    for line in front.split_inclusive('\n') {
        if line.trim_start().starts_with('#') {
            candidates.push((at, at + line.len()));
        }
        at += line.len();
    }
    if candidates.is_empty() {
        return Vec::new();
    }
    let props = |text: &str| parse("note.md", text).props;
    let all = props(front);
    let without = |skip: &[(usize, usize)]| {
        let mut text = String::with_capacity(front.len());
        let mut from = 0;
        for (start, end) in skip {
            text.push_str(&front[from..*start]);
            from = *end;
        }
        text.push_str(&front[from..]);
        text
    };
    let line = |(start, end): (usize, usize)| (front[start..end].trim_end().to_string(), true);
    if props(&without(&candidates)) == all {
        return candidates.into_iter().map(line).collect();
    }
    let checks = MAX_COMMENT_CHECKS.min(MAX_COMMENT_CHECK_BYTES / front.len().max(1));
    candidates
        .iter()
        .enumerate()
        .filter(|(n, span)| *n >= checks || props(&without(&[**span])) == all)
        .map(|(_, span)| line(*span))
        .collect()
}

fn count(titles: &[String], title: &str) -> usize {
    titles.iter().filter(|t| *t == title).count()
}

/// One commit's effect on a note's lines: who made it (`None` for a move)
/// and each line's number of copies before and after.
struct LineStep {
    by: Option<ChangedBy>,
    before: BTreeMap<String, usize>,
    after: BTreeMap<String, usize>,
}

fn owned_counts(lines: &[(String, bool)]) -> BTreeMap<String, usize> {
    line_counts(lines)
        .into_iter()
        .map(|(line, n)| (line.to_string(), n))
        .collect()
}

/// Lines, so prose with no `^anchor` is a person's too: replays `steps`
/// (newest first) from the oldest, keeping who added each copy of each line
/// still in the note. Copies there before the oldest commit in view, or added
/// by a move, have no author, so stay locked. When copies go, an agent's go
/// first: whose copy was removed cannot be told, and a person's is kept.
fn replay_lines(lines: &mut BTreeMap<String, Vec<Option<ChangedBy>>>, steps: &[LineStep]) {
    for (line, copies) in lines.iter_mut() {
        let wanted = copies.len();
        let count = |counts: &BTreeMap<String, usize>| counts.get(line).copied().unwrap_or(0);
        let mut owners: Vec<Option<ChangedBy>> = match steps.last() {
            Some(oldest) => vec![None; count(&oldest.before)],
            None => Vec::new(),
        };
        for step in steps.iter().rev() {
            let (from, to) = (count(&step.before), count(&step.after));
            fit(&mut owners, from);
            if to > from {
                owners.extend(std::iter::repeat_n(step.by.clone(), to - from));
            } else {
                drop_copies(&mut owners, from - to);
            }
        }
        fit(&mut owners, wanted);
        *copies = owners;
    }
}

/// Makes `owners` hold `n` copies where history disagrees (merges, edits it
/// missed): copies it lacks have no author, ones it has too many of go as
/// [`drop_copies`] picks.
fn fit(owners: &mut Vec<Option<ChangedBy>>, n: usize) {
    let extra = owners.len().saturating_sub(n);
    drop_copies(owners, extra);
    owners.resize(n, None);
}

/// Removes `n` copies' owners, an agent's (newest first) before a person's.
fn drop_copies(owners: &mut Vec<Option<ChangedBy>>, n: usize) {
    for _ in 0..n {
        let automated = owners
            .iter()
            .rposition(|by| by.as_ref().is_some_and(|by| !by.locks_automated()));
        match automated {
            Some(at) => {
                owners.remove(at);
            },
            None => {
                owners.pop();
            },
        }
    }
}

fn line_counts(lines: &[(String, bool)]) -> BTreeMap<&str, usize> {
    let mut counts = BTreeMap::new();
    for (line, _) in lines {
        *counts.entry(line.as_str()).or_insert(0) += 1;
    }
    counts
}

/// The first of the person's lines (`locked`, once per copy of theirs) that
/// `new` no longer has where it was. The two versions are aligned line by
/// line, as a diff would; a line the alignment drops (deleted, changed, moved
/// elsewhere, re-indented, or hidden in a `%%` comment or a code fence) is
/// gone. A text is refused once more copies of it go than others than the
/// person added, so an agent may take back its own copy wherever it sits.
fn dropped_line<'a>(
    locked: &'a [String],
    old: &[(String, bool)],
    new: &[(String, bool)],
) -> Option<&'a str> {
    let mut owned: BTreeMap<&str, usize> = BTreeMap::new();
    for line in locked {
        *owned.entry(line.as_str()).or_insert(0) += 1;
    }
    // Only the texts the person owns are aligned, so moving anyone else's
    // lines around them cannot make the alignment give theirs up.
    let theirs = |lines: &[(String, bool)]| -> Vec<(String, bool)> {
        lines
            .iter()
            .filter(|(line, _)| owned.contains_key(line.as_str()))
            .cloned()
            .collect()
    };
    let (old, new) = (theirs(old), theirs(new));
    let mut gone: BTreeMap<(&str, bool), usize> = BTreeMap::new();
    let deadline = std::time::Instant::now() + ALIGN_DEADLINE;
    for op in capture_diff_slices_deadline(Algorithm::Myers, &old, &new, Some(deadline)) {
        let (start, len) = match op {
            DiffOp::Delete {
                old_index, old_len, ..
            }
            | DiffOp::Replace {
                old_index, old_len, ..
            } => (old_index, old_len),
            DiffOp::Equal { .. } | DiffOp::Insert { .. } => continue,
        };
        for (line, shown) in &old[start..start + len] {
            *gone.entry((line.as_str(), *shown)).or_insert(0) += 1;
        }
    }
    // Copies of `line` still there at visibility `shown`.
    let left = |line: &str, shown: bool| {
        let copies = old
            .iter()
            .filter(|(text, visible)| text == line && *visible == shown)
            .count();
        copies.saturating_sub(gone.get(&(line, shown)).copied().unwrap_or(0))
    };
    owned
        .into_iter()
        .find(|(line, theirs)| {
            // Enough copies stay, and a hidden one never stands in for a
            // shown one: as many stay shown as could have been theirs.
            let shown_before = old
                .iter()
                .filter(|(text, shown)| text == line && *shown)
                .count();
            let (shown, hidden) = (left(line, true), left(line, false));
            shown + hidden < *theirs || shown < (*theirs).min(shown_before)
        })
        .map(|(line, _)| line)
}

#[derive(Default)]
struct Snapshot {
    blocks: BTreeMap<String, Vec<String>>,
    props: BTreeMap<String, String>,
    link_lists: BTreeMap<String, BTreeSet<String>>,
    /// `##` titles, each as often as it occurs.
    sections: Vec<String>,
    /// The body's lines, each with whether it shows (see `parse::body_lines`).
    lines: Vec<(String, bool)>,
}

impl Snapshot {
    fn of(source: &str) -> Self {
        let parsed = parse("note.md", source);
        // Every occurrence counts: a copy sharing an anchor or a title
        // must not hide a change to another.
        let mut blocks: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for block in parse::split_blocks(source) {
            if let Some(anchor) = block.anchor {
                blocks.entry(anchor).or_default().push(block.text);
            }
        }
        let mut props = BTreeMap::new();
        let mut link_lists = BTreeMap::new();
        for (key, value) in &parsed.props {
            props.insert(key.clone(), value.to_string());
            if let Value::Array(items) = value {
                // Every entry, link or not, so a person's plain values in a
                // list (`tagged: [books]`, `friends: ["met in 2019"]`) lock too.
                let has_links = !parse::property_link_targets(value).is_empty();
                if has_links || key == "tagged" {
                    let entries: BTreeSet<String> = items.iter().flat_map(list_entries).collect();
                    link_lists.insert(key.clone(), entries);
                }
            }
        }
        let sections = parse::sections(source)
            .into_iter()
            .map(|s| s.title)
            .collect();
        Self {
            blocks,
            props,
            link_lists,
            sections,
            lines: frontmatter_comments(source)
                .into_iter()
                .chain(parse::body_lines(source))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huge_frontmatter_is_not_parsed_again_per_hash_line() {
        // `#` lines inside a block scalar: taking all out changes a value,
        // so each would be checked alone, re-parsing the whole frontmatter.
        let mut source = String::from("---\nid: 01J\nnotes: |\n");
        for n in 0..40 {
            source.push_str(&format!("  # line {n}\n"));
        }
        source.push_str(&"  filler text for a large frontmatter\n".repeat(60_000));
        source.push_str("---\nBody.\n");
        let comments = frontmatter_comments(&source);
        // Past the byte budget none is checked: all are kept as comments.
        assert_eq!(comments.len(), 40);

        let small = "---\nid: 01J\n# a comment\nnotes: |\n  # in a value\n---\nBody.\n";
        let lines: Vec<String> = frontmatter_comments(small)
            .into_iter()
            .map(|(l, _)| l)
            .collect();
        assert_eq!(lines, ["# a comment"]);
    }
}
