//! Which of a vault's history the app may believe. A vault folder is synced
//! and shared, so its `.git` may come from someone else: its commits' authors
//! decide the authorship locks, and its files decide where commits are
//! written. So the repository must live wholly inside the vault, and only
//! commits made after the app took it on are believed: the floor (the `HEAD`
//! it found) is kept beside the index, outside the vault, where a synced
//! folder cannot rewrite it. Older commits are nobody's, so their text stays
//! locked.

use {
    crate::Error,
    gix::{ObjectId, Repository},
    std::{
        collections::HashSet,
        fs,
        path::{Path, PathBuf},
    },
    walkdir::WalkDir,
};

/// Commits followed back from the floor: as far as any log walk goes.
const MAX_UNTRUSTED: usize = 2_000;

/// Refuses a repository whose `.git` is not a plain folder in `root`, or
/// holds a link leading anywhere, so no commit is written outside the vault.
pub(super) fn check_location(root: &Path, git_dir: &Path) -> Result<(), Error> {
    let refuse = |why: &str| Err(Error::Invalid(format!("the vault's .git {why}")));
    let dot_git = root.join(".git");
    let plain = fs::symlink_metadata(&dot_git).is_ok_and(|meta| meta.is_dir());
    let same = match (fs::canonicalize(&dot_git), fs::canonicalize(git_dir)) {
        (Ok(dot_git), Ok(git_dir)) => dot_git == git_dir,
        _ => false,
    };
    if !plain || !same {
        return refuse("is not a folder inside it");
    }
    for entry in WalkDir::new(&dot_git).follow_links(false) {
        let entry = entry.map_err(|error| Error::Invalid(format!("the vault's .git: {error}")))?;
        if entry.path_is_symlink() {
            return refuse("holds a link out of it");
        }
    }
    Ok(())
}

/// Where the floor for the vault indexed at `index_file` is kept.
pub(super) fn floor_file(index_file: &Path) -> PathBuf {
    let mut name = index_file.as_os_str().to_owned();
    name.push(".history-floor");
    PathBuf::from(name)
}

/// The floor for this vault: `None` when the app made the whole history
/// (it created the repository), else the `HEAD` it found when it first took
/// the repository on, kept in `floor` from then on. With no file to keep it
/// in, every existing commit is below the floor.
pub(super) fn floor(
    repo: &Repository,
    created: bool,
    floor: Option<&Path>,
) -> Result<Option<String>, Error> {
    let kept = floor.and_then(|file| fs::read_to_string(file).ok());
    if let Some(kept) = kept {
        let kept = kept.trim();
        return Ok((!kept.is_empty()).then(|| kept.to_string()));
    }
    let found = if created {
        None
    } else {
        super::repo::head_commit_id(repo).map(|id| id.to_string())
    };
    if let Some(file) = floor {
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(file, found.as_deref().unwrap_or(""))?;
    }
    Ok(found)
}

/// The floor and the commits it reaches by first parents (as log walks go):
/// the ones not to believe.
pub(super) fn untrusted(repo: &Repository, floor: Option<&str>) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut at = floor.and_then(|oid| ObjectId::from_hex(oid.as_bytes()).ok());
    while let Some(id) = at {
        if out.len() >= MAX_UNTRUSTED || !out.insert(id.to_string()) {
            break;
        }
        at = repo
            .find_commit(id)
            .ok()
            .and_then(|commit| commit.parent_ids().next().map(|parent| parent.detach()));
    }
    out
}
