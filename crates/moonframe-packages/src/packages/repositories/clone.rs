//! A plugin repository's clone: bare, one commit deep, and without the files,
//! which git fetches as they are read.

use {
    crate::packages::git::runner::Job,
    std::{
        ffi::OsStr,
        fs,
        path::{Path, PathBuf},
    },
};

/// What was fetched last.
const AT: &str = "refs/moonframe/at";
/// The most bytes read of the names of a repository's files: some hundred
/// thousands of them.
const NAMES: u64 = 64 * 1024 * 1024;

pub(super) fn path(kept: &Path) -> PathBuf {
    kept.join("repository.git")
}

/// Only the private bare cache uses these names. All its Git writers,
/// including lazy downloads during install, hold the same outer file lock.
/// A force-killed Git cannot roll its unfinished lockfiles back itself.
pub(super) fn recover(kept: &Path) -> Result<(), String> {
    let clone = path(kept);
    let refs = clone.join("refs");
    let namespace = refs.join("moonframe");
    // Never follow a redirected cache or ref directory to someone else's locks.
    for dir in [kept, &clone, &refs, &namespace] {
        if dir.is_symlink() {
            return Err(format!(
                "Unexpected symlink in catalog cache: {}",
                dir.display()
            ));
        }
    }
    for lock in [
        clone.join("config.lock"),
        clone.join("shallow.lock"),
        clone.join("packed-refs.lock"),
        clone.join("FETCH_HEAD.lock"),
        clone.join(format!("{AT}.lock")),
    ] {
        match fs::remove_file(&lock) {
            Ok(()) => {},
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Err(error) => return Err(format!("{}: {error}", lock.display())),
        }
    }
    Ok(())
}

/// Fetches the commit `reference` names at `url`, else its default branch's,
/// into `clone`, made if it is not there. A host that can't leave the files
/// out sends those of that commit too.
pub(super) fn fetch(
    job: &Job<'_>,
    clone: &Path,
    url: &str,
    reference: Option<&str>,
) -> Result<String, String> {
    if !clone.join("HEAD").is_file() {
        fs::create_dir_all(clone).map_err(|error| format!("{}: {error}", clone.display()))?;
        job.run(clone, &["init", "--quiet", "--bare", "--template="])?;
    }
    job.run(clone, &["config", "remote.origin.url", url])?;
    let from = format!("+{}:{AT}", reference.unwrap_or("HEAD"));
    job.with(
        clone,
        &[
            // Nor is a host that stopped answering waited for.
            ("GIT_HTTP_LOW_SPEED_LIMIT", OsStr::new("1000")),
            ("GIT_HTTP_LOW_SPEED_TIME", OsStr::new("30")),
        ],
        &[
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-auto-maintenance",
            "--depth=1",
            "--filter=blob:none",
            "origin",
            &from,
        ],
    )?;
    job.run(clone, &[
        "rev-parse",
        "--verify",
        &format!("{AT}^{{commit}}"),
    ])
}

/// The text of `file`, at the root of `commit`, if it is there; an error if
/// it is over `most` bytes.
pub(super) fn read(
    job: &Job<'_>,
    clone: &Path,
    commit: &str,
    file: &str,
    most: u64,
) -> Result<Option<String>, String> {
    // Asked of what is here first, as looking for a missing one is not free.
    if job
        .run(clone, &["ls-tree", "--name-only", commit, "--", file])?
        .is_empty()
    {
        return Ok(None);
    }
    let file = format!("{commit}:{file}");
    job.within(clone, &["cat-file", "blob", &file], most)
        .map(Some)
}

/// Git's name for what `folder` holds at `commit`.
pub(super) fn tree(
    job: &Job<'_>,
    clone: &Path,
    commit: &str,
    folder: &str,
) -> Result<String, String> {
    // `040000 tree <name>\t<folder>`; a file, a link or a submodule is none.
    let listed = job.run(clone, &["ls-tree", "-d", commit, "--", folder])?;
    (listed.strip_prefix("040000 tree "))
        .and_then(|line| line.split_once('\t'))
        .map(|(tree, _)| tree.to_owned())
        .ok_or_else(|| format!("the repository has no folder `{folder}`"))
}

/// The files of `commit` by path, each with git's name for what it holds.
/// Links and submodules are none.
pub(super) fn files(
    job: &Job<'_>,
    clone: &Path,
    commit: &str,
) -> Result<Vec<(String, String)>, String> {
    let args = ["ls-tree", "-r", "-z", "--full-tree", commit];
    let listed = job.within(clone, &args, NAMES)?;
    Ok((listed.split('\0'))
        .filter_map(|line| {
            let (what, path) = line.split_once('\t')?;
            let blob = what
                .strip_prefix("100")
                .and_then(|what| what.split_once(" blob "));
            Some((path.to_owned(), blob?.1.to_owned()))
        })
        .collect())
}

/// Git's name for a folder of `files`, by name, made in `clone`: they need
/// not be fetched yet.
pub(super) fn tree_of<'a>(
    job: &Job<'_>,
    clone: &Path,
    files: impl Iterator<Item = (String, &'a str)>,
) -> Result<String, String> {
    let listed: String = files
        .map(|(name, blob)| format!("100644 blob {blob}\t{name}\n"))
        .collect();
    job.fed(clone, &["mktree", "--missing"], &listed)
}

/// Writes the files of `tree` in `folder`, fetching them all at once.
pub(super) fn checkout(
    job: &Job<'_>,
    clone: &Path,
    tree: &str,
    folder: &Path,
) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("{}: {error}", folder.display());
    fs::create_dir_all(folder).map_err(failed)?;
    // Whole, as git runs elsewhere; not `canonicalize`, whose `\\?\` paths on
    // Windows git does not take.
    let folder = std::path::absolute(folder).map_err(failed)?;
    let dir = std::path::absolute(clone).map_err(failed)?;
    // Of its own, so two installs from one clone don't meet.
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let index = scratch.path().join("index");
    job.with(
        clone,
        &[
            ("GIT_DIR", dir.as_os_str()),
            ("GIT_WORK_TREE", folder.as_os_str()),
            ("GIT_INDEX_FILE", index.as_os_str()),
        ],
        &["read-tree", "-m", "-u", tree],
    )
    .map(drop)
}
