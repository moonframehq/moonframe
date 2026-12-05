//! Per-node commit log (following renames by frontmatter `id:`), vault-wide
//! commit log, and line-level version diffs via `similar`.

use {
    super::{
        Actor, ChangeKind, DiffLine, HistoryEntry, MAX_SEARCH_BYTES, NodeDiff,
        repo::{
            blob_at, commit_changes, commit_timestamp_ms, entry_oid_at, head_commit_id, paths_at,
        },
    },
    crate::Error,
    gix::{ObjectId, Repository, bstr::ByteSlice},
    similar::{ChangeTag, TextDiff},
};

/// Vault-wide commit log walking first-parent chain from `before_oid` (or `HEAD`).
pub(super) fn log_all(
    repo: &Repository,
    limit: usize,
    before_oid: Option<&str>,
) -> Result<Vec<HistoryEntry>, Error> {
    let start = resolve_start(repo, before_oid)?;
    let Some(mut current) = start else {
        return Ok(Vec::new());
    };
    let cap = limit.clamp(1, 500);
    let mut out = Vec::new();
    while out.len() < cap {
        let commit = repo
            .find_commit(current)
            .map_err(|e| Error::Invalid(format!("git commit: {e}")))?;
        let parent = commit.parent_ids().next().map(|id| id.detach());
        out.push(entry_of(&commit, parent, None));
        match parent {
            Some(next) => current = next,
            None => break,
        }
    }
    Ok(out)
}

/// Per-node commit log for `path`: returns commits where the note's blob changed,
/// automatically following renames/moves by matching frontmatter `id:` ULID.
pub(super) fn log_path(
    repo: &Repository,
    path: &str,
    limit: usize,
    before_oid: Option<&str>,
) -> Result<Vec<HistoryEntry>, Error> {
    let start = resolve_start(repo, before_oid)?;
    let Some(mut current) = start else {
        return Ok(Vec::new());
    };
    let cap = limit.clamp(1, 500);
    let mut active_path = path.to_string();
    let mut tracked_id: Option<String> =
        blob_at(repo, current, &active_path).and_then(|bytes| frontmatter_id(&bytes));
    // A later page may start before a rename: the note lived elsewhere then.
    // Follow its renames from `HEAD` down to where this page starts.
    if tracked_id.is_none()
        && let Some(before) = before_oid
        && let Some((old_path, id)) = path_before(repo, path, before)?
    {
        active_path = old_path;
        tracked_id = Some(id);
    }
    let mut out = Vec::new();

    // Walk up to 2,000 commits max to keep pathological histories bounded.
    let started = std::time::Instant::now();
    for _ in 0..2_000 {
        if out.len() >= cap || started.elapsed() > super::WALK_DEADLINE {
            break;
        }
        let commit = repo
            .find_commit(current)
            .map_err(|e| Error::Invalid(format!("git commit: {e}")))?;
        let parent = commit.parent_ids().next().map(|id| id.detach());
        let cur_blob = entry_oid_at(repo, current, &active_path);
        let par_blob = parent.and_then(|p| entry_oid_at(repo, p, &active_path));

        if cur_blob != par_blob {
            if cur_blob.is_some() && tracked_id.is_none() {
                tracked_id =
                    blob_at(repo, current, &active_path).and_then(|bytes| frontmatter_id(&bytes));
            }
            out.push(entry_of(&commit, parent, Some(active_path.clone())));

            // If the file did not exist at `active_path` in the parent, check if
            // this commit renamed/moved it from another path with the same `id:`.
            if cur_blob.is_some()
                && par_blob.is_none()
                && let (Some(parent_oid), Some(wanted_id)) = (parent, tracked_id.as_deref())
                && let Some(old_path) = find_renamed_source(repo, current, parent_oid, wanted_id)?
            {
                active_path = old_path;
            }
        }

        match parent {
            Some(next) => current = next,
            None => break,
        }
    }

    Ok(out)
}

/// Commits [`path_before`] follows a note's renames through at most.
const MAX_FOLLOWED: usize = 50_000;

/// The path the note now at `path` had just before commit `before`, and its
/// `id:`, following its renames from `HEAD` as [`log_path`] does: by the
/// paths it was moved from, never by searching for its `id:`, which any
/// other note may copy.
fn path_before(
    repo: &Repository,
    path: &str,
    before: &str,
) -> Result<Option<(String, String)>, Error> {
    let before = ObjectId::from_hex(before.as_bytes())
        .map_err(|e| Error::Invalid(format!("invalid oid {before}: {e}")))?;
    let Some(mut current) = head_commit_id(repo) else {
        return Ok(None);
    };
    let Some(id) = blob_at(repo, current, path).and_then(|bytes| frontmatter_id(&bytes)) else {
        return Ok(None);
    };
    let mut active_path = path.to_string();
    let started = std::time::Instant::now();
    for _ in 0..MAX_FOLLOWED {
        if started.elapsed() > super::WALK_DEADLINE {
            return Ok(None);
        }
        let commit = repo
            .find_commit(current)
            .map_err(|e| Error::Invalid(format!("git commit: {e}")))?;
        let Some(parent) = commit.parent_ids().next().map(|id| id.detach()) else {
            return Ok(None);
        };
        if entry_oid_at(repo, current, &active_path).is_some()
            && entry_oid_at(repo, parent, &active_path).is_none()
            && let Some(old_path) = find_renamed_source(repo, current, parent, &id)?
        {
            active_path = old_path;
        }
        if current == before {
            return Ok(Some((active_path, id)));
        }
        current = parent;
    }
    Ok(None)
}

/// The path and bytes of the one note carrying frontmatter `id` at
/// `commit`; `None` when none does, or when several do: an `id:` is only
/// text, and anyone may copy one into a note of their own. A tree from
/// elsewhere may hold endless notes: the search reads at most
/// `MAX_SEARCH_BYTES`, and gives up past it.
pub(super) fn find_by_id(
    repo: &Repository,
    commit: ObjectId,
    id: &str,
) -> Result<Option<(String, Vec<u8>)>, Error> {
    let mut read = 0_usize;
    let mut found = None;
    for path in paths_at(repo, commit)? {
        if !crate::is_note(&path) {
            continue;
        }
        if let Some(bytes) = blob_at(repo, commit, &path) {
            read += bytes.len();
            if read > MAX_SEARCH_BYTES {
                return Err(Error::Invalid(format!(
                    "too much to search at {commit} for the note with id {id}"
                )));
            }
            if frontmatter_id(&bytes).as_deref() == Some(id) {
                if found.is_some() {
                    return Ok(None);
                }
                found = Some((path, bytes));
            }
        }
    }
    Ok(found)
}

/// Finds a path deleted in `commit_id` whose blob in `parent_id` carries `wanted_id`.
fn find_renamed_source(
    repo: &Repository,
    commit_id: ObjectId,
    parent_id: ObjectId,
    wanted_id: &str,
) -> Result<Option<String>, Error> {
    let changes = commit_changes(repo, commit_id)?;
    for changed in changes {
        if changed.change != ChangeKind::Deleted {
            continue;
        }
        if let Some(bytes) = blob_at(repo, parent_id, &changed.path)
            && frontmatter_id(&bytes).as_deref() == Some(wanted_id)
        {
            return Ok(Some(changed.path));
        }
    }
    Ok(None)
}

/// The `id:` in a note's frontmatter, parsing the frontmatter alone.
pub(super) fn frontmatter_id(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    crate::parse("note.md", &text[..crate::parse::body_start(text)]).id
}

fn resolve_start(repo: &Repository, before_oid: Option<&str>) -> Result<Option<ObjectId>, Error> {
    match before_oid {
        Some(hex) => {
            let oid = ObjectId::from_hex(hex.as_bytes())
                .map_err(|e| Error::Invalid(format!("invalid oid {hex}: {e}")))?;
            let commit = repo
                .find_commit(oid)
                .map_err(|e| Error::Invalid(format!("git commit {hex}: {e}")))?;
            Ok(commit.parent_ids().next().map(|id| id.detach()))
        },
        None => Ok(head_commit_id(repo)),
    }
}

pub(super) fn entry_of(
    commit: &gix::Commit<'_>,
    parent: Option<ObjectId>,
    path: Option<String>,
) -> HistoryEntry {
    let (author_name, actor) = match commit.author() {
        Ok(sig) => {
            let name = sig.name.to_str_lossy().into_owned();
            let email = sig.email.to_str_lossy();
            (name, Actor::from_email(&email))
        },
        Err(_) => (String::new(), None),
    };
    let message = commit
        .message_raw_sloppy()
        .to_str_lossy()
        .trim_end()
        .to_string();
    let trailer = format!("\n\n{}", super::MOVE_TRAILER);
    // Only a one-line summary and the trailer: no text a note's name or a
    // heading put in the message can pass for it.
    let (message, moved) = match message.strip_suffix(&trailer) {
        Some(summary) if !summary.contains(['\n', '\r']) => (summary.to_string(), true),
        _ => (message, false),
    };
    HistoryEntry {
        oid: commit.id().to_string(),
        actor,
        author_name,
        at_ms: commit_timestamp_ms(commit),
        message,
        moved,
        parent: parent.map(|id| id.to_string()),
        path,
    }
}

/// Line diff between two versions of a note.
pub(super) fn diff_texts(
    path: &str,
    from_oid: &str,
    to_oid: &str,
    old_text: &str,
    new_text: &str,
) -> NodeDiff {
    // Past the deadline the diff comes out coarser, never slower.
    let diff = TextDiff::configure()
        .deadline(std::time::Instant::now() + std::time::Duration::from_secs(1))
        .diff_lines(old_text, new_text);
    let lines = diff
        .iter_all_changes()
        .map(|change| DiffLine {
            tag: match change.tag() {
                ChangeTag::Equal => "equal",
                ChangeTag::Insert => "insert",
                ChangeTag::Delete => "delete",
            },
            line: change.value().trim_end_matches('\n').to_string(),
        })
        .collect();
    NodeDiff {
        path: path.to_string(),
        from_oid: from_oid.to_string(),
        to_oid: to_oid.to_string(),
        lines,
    }
}
