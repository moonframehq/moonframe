//! History-derived authorship and locks: walks up to `LOCK_HISTORY_DEPTH`
//! commits of a note to determine who last modified each anchored block (`^id`),
//! frontmatter property, individual relation/tag list entry, and `##` section.
//!
//! No `locked:` flags are ever stored in Markdown; locks are computed purely
//! from commit authors so history and locks can never disagree.

use {
    super::{Authorship, ChangedBy, LinkLocks, Locks, log::log_path, repo::blob_at},
    crate::{Error, parse, text},
    gix::{ObjectId, Repository},
    serde_json::Value,
    std::collections::{BTreeMap, BTreeSet},
};

/// Maximum number of commits inspected when computing per-node locks.
pub const LOCK_HISTORY_DEPTH: usize = 200;

/// Walks `path`'s commit history (following renames by `id:`) and attributes
/// every anchored block, frontmatter key, link-list entry, and `##` section.
pub(super) fn walk_authorship(
    repo: &Repository,
    path: &str,
    depth: usize,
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
        return Ok(Authorship::default());
    };
    let head_text = String::from_utf8_lossy(&head_bytes);
    let current = Snapshot::of(&head_text);

    let mut authorship = Authorship {
        blocks: current.blocks.keys().map(|k| (k.clone(), None)).collect(),
        properties: current.props.keys().map(|k| (k.clone(), None)).collect(),
        entries: BTreeMap::new(),
        lists: current.link_lists.keys().cloned().collect(),
        // Every `##` section, and the text outside them under `PREAMBLE`.
        sections: current.prose.keys().map(|s| (s.clone(), None)).collect(),
    };
    for (key, links) in &current.link_lists {
        let entry_map = authorship.entries.entry(key.clone()).or_default();
        for link in links {
            entry_map.insert(link.clone(), (None, true));
        }
    }

    for (idx, entry) in entries.iter().enumerate() {
        // Pure rename/link-rewrite commits should not steal authorship of blocks.
        if entry.moved {
            continue;
        }
        let oid = ObjectId::from_hex(entry.oid.as_bytes())
            .map_err(|e| Error::Invalid(format!("oid: {e}")))?;
        let commit_path = entry.path.as_deref().unwrap_or(path);
        let after_text =
            blob_at(repo, oid, commit_path).map(|b| String::from_utf8_lossy(&b).into_owned());
        let before_text = match entries.get(idx + 1) {
            Some(prev) => {
                let prev_oid = ObjectId::from_hex(prev.oid.as_bytes()).ok();
                let prev_path = prev.path.as_deref().unwrap_or(commit_path);
                prev_oid
                    .and_then(|p| blob_at(repo, p, prev_path))
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
            },
            None => None,
        };

        let after = after_text.as_deref().map(Snapshot::of).unwrap_or_default();
        let before = before_text.as_deref().map(Snapshot::of).unwrap_or_default();
        let who = ChangedBy {
            actor: entry.actor,
            author_name: entry.author_name.clone(),
            at_ms: entry.at_ms,
        };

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

        // `##` sections: first commit that introduced, renamed or rewrote the
        // section's text owns it, so prose with no `^anchor` is attributed too.
        for (title, slot) in &mut authorship.sections {
            if slot.is_some() {
                continue;
            }
            let now = after.prose.get(title);
            if now.is_some() && now != before.prose.get(title) {
                *slot = Some(who.clone());
            }
        }
    }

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

        let preamble = self.sections.get(PREAMBLE).is_some_and(locked);
        let sections: Vec<String> = self
            .sections
            .iter()
            .filter(|(title, by)| title.as_str() != PREAMBLE && locked(by))
            .map(|(title, _)| title.clone())
            .collect();

        Locks {
            blocks,
            properties,
            entries,
            sections,
            preamble,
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
        for (key, lock) in &self.entries {
            let has = |shot: &Snapshot, target: &str| {
                shot.link_lists
                    .get(key)
                    .is_some_and(|links| links.contains(&text::key(target)))
            };
            let dropped = lock.kept.iter().find(|t| has(&old, t) && !has(&new, t));
            let returned = lock.refused.iter().find(|t| !has(&old, t) && has(&new, t));
            if let Some(target) = dropped.or(returned) {
                return refuse(format!("relation {key:?} -> {target:?}"));
            }
        }
        if let Some(title) = self
            .sections
            .iter()
            .find(|title| !keeps(old.prose.get(*title), new.prose.get(*title)))
        {
            return refuse(format!("section {title:?}"));
        }
        if self.preamble && !keeps(old.prose.get(PREAMBLE), new.prose.get(PREAMBLE)) {
            return refuse("the text outside its sections".to_string());
        }
        Ok(())
    }
}

/// Whether each of the person's texts in `old` is still whole in the text at
/// the same place in `new`: every line of it there, in order, with any lines
/// added around or between them. Adding (a captured bullet, a paragraph at a
/// section's end) passes; changing or dropping a line does not.
fn keeps(old: Option<&Vec<String>>, new: Option<&Vec<String>>) -> bool {
    let Some(old) = old else {
        return true;
    };
    let new = new.map(Vec::as_slice).unwrap_or_default();
    old.len() <= new.len()
        && old.iter().zip(new).all(|(old, new)| {
            let mut lines = new.lines().map(str::trim);
            old.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .all(|line| lines.any(|candidate| candidate == line))
        })
}

#[derive(Default)]
struct Snapshot {
    blocks: BTreeMap<String, Vec<String>>,
    props: BTreeMap<String, String>,
    link_lists: BTreeMap<String, BTreeSet<String>>,
    /// Each `##` section's text by title, and the body outside every section
    /// under [`PREAMBLE`] (when there is any).
    prose: BTreeMap<String, Vec<String>>,
}

/// The key of a note's text outside its `##` sections: a line break, which
/// no heading's title (one line, even an empty one) can hold.
const PREAMBLE: &str = "\n";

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
            if let Value::Array(_) = value {
                let targets: BTreeSet<String> = parse::property_link_targets(value)
                    .into_iter()
                    .map(|t| text::key(&t))
                    .collect();
                if !targets.is_empty() || key == "tagged" {
                    link_lists.insert(key.clone(), targets);
                }
            }
        }
        let mut prose: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut outside = String::new();
        let mut at = parse::body_start(source);
        for section in parse::sections(source) {
            outside.push_str(source.get(at..section.start).unwrap_or(""));
            at = at.max(section.end);
            let body = source.get(section.body_start..section.end).unwrap_or("");
            prose
                .entry(section.title)
                .or_default()
                .push(body.trim().to_string());
        }
        outside.push_str(source.get(at..).unwrap_or(""));
        if !outside.trim().is_empty() {
            prose.insert(PREAMBLE.to_string(), vec![outside.trim().to_string()]);
        }
        Self {
            blocks,
            props,
            link_lists,
            prose,
        }
    }
}
