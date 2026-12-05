//! Which of a vault's history the app may believe. A vault folder is synced
//! and shared, so its `.git` may come from someone else: its commits' authors
//! decide the authorship locks, and its files decide where commits are
//! written. So the repository must live wholly inside the vault, objects and
//! all, and only commits the app itself made are believed: their oids are
//! kept beside the index, outside the vault, where a synced folder cannot
//! rewrite them. Any other commit is nobody's, so its text stays locked.

use {
    crate::Error,
    gix::Repository,
    std::{
        collections::HashSet,
        fs::{self, OpenOptions},
        io::Write as _,
        path::{Path, PathBuf},
        sync::{Mutex, PoisonError},
    },
    walkdir::WalkDir,
};

/// Refuses a repository whose `.git` is not a plain folder in `root`, holds
/// a link leading anywhere, borrows objects or a common dir from elsewhere,
/// or names another worktree, so nothing is read from or written outside the
/// vault. Checked in full when the vault opens.
pub(super) fn check_location(root: &Path, repo: &Repository) -> Result<(), Error> {
    check_quickly(root, repo)?;
    for (seen, entry) in WalkDir::new(root.join(".git"))
        .follow_links(false)
        .into_iter()
        .enumerate()
    {
        if seen >= MAX_FULL_ENTRIES {
            return Err(Error::Invalid(format!(
                "the vault's .git holds more than {MAX_FULL_ENTRIES} files"
            )));
        }
        let entry = entry.map_err(|error| Error::Invalid(format!("the vault's .git: {error}")))?;
        if entry.path_is_symlink() {
            return Err(Error::Invalid(
                "the vault's .git holds a link out of it".to_string(),
            ));
        }
    }
    Ok(())
}

/// Files [`check_location`] looks through at most when the vault opens. A
/// vault's own history writes a few loose objects a save, so even years of
/// it stay well under; a `.git` from elsewhere could hold endless ones.
const MAX_FULL_ENTRIES: usize = if cfg!(test) {
    5_000
} else {
    2_000_000
};

/// Loose refs and object folders [`check_quickly`] looks through at most. A
/// vault's own history keeps a handful of refs and 256 object folders; a
/// `.git` from elsewhere could hold millions, walked on every open.
const MAX_QUICK_ENTRIES: usize = 10_000;

/// The part of [`check_location`] cheap enough for every time the repository
/// is opened, so a `.git` swapped in while the vault is open is refused too:
/// everything but the walk through every object, with its top folders checked
/// for links instead.
pub(super) fn check_quickly(root: &Path, repo: &Repository) -> Result<(), Error> {
    let git_dir = repo.git_dir();
    for top in [
        "objects",
        "refs",
        "index",
        "HEAD",
        "config",
        "moonbase-write.lock",
    ] {
        if fs::symlink_metadata(git_dir.join(top)).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(Error::Invalid(format!("the vault's .git/{top} is a link")));
        }
    }
    // Where commits write: every ref, and the object folders (not the objects).
    let refs = WalkDir::new(git_dir.join("refs")).follow_links(false);
    let objects = WalkDir::new(git_dir.join("objects"))
        .follow_links(false)
        .max_depth(1);
    for (seen, entry) in refs.into_iter().chain(objects).enumerate() {
        if seen >= MAX_QUICK_ENTRIES {
            return Err(Error::Invalid(format!(
                "the vault's .git holds more than {MAX_QUICK_ENTRIES} refs and object folders"
            )));
        }
        if entry.is_ok_and(|entry| entry.path_is_symlink()) {
            return Err(Error::Invalid(
                "the vault's .git holds a link out of it".to_string(),
            ));
        }
    }
    for borrowed in [
        "commondir",
        "objects/info/alternates",
        "objects/info/http-alternates",
    ] {
        if git_dir.join(borrowed).exists() {
            return Err(Error::Invalid(format!(
                "the vault's .git borrows {borrowed}"
            )));
        }
    }
    let inside = |path: &Path, of: &Path| match (fs::canonicalize(path), fs::canonicalize(of)) {
        (Ok(path), Ok(of)) => path == of,
        _ => false,
    };
    if !inside(repo.common_dir(), git_dir) || !repo.workdir().is_some_and(|work| inside(work, root))
    {
        return Err(Error::Invalid(
            "the vault's .git works on a folder other than the vault".to_string(),
        ));
    }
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
    Ok(())
}

/// The commits the app made, which are the only ones believed for
/// authorship: one oid per line in a file beside the index, outside the
/// vault. A commit found in the repository but not listed (someone else's,
/// or the app's from before this record) is nobody's, so its text stays
/// locked. With no file to keep the list in, or one inside the vault (where
/// whatever syncs it could add to it), nothing is believed.
#[derive(Default)]
pub(super) struct Made {
    file: Option<PathBuf>,
    /// The oids, and the file's length when they were read: another app
    /// on the same vault appends its own, read again when it grows.
    oids: Mutex<(HashSet<String>, u64)>,
}

impl Made {
    /// The list kept for the vault at `root` indexed at `index_file`.
    pub(super) fn load(root: &Path, index_file: Option<&Path>) -> Self {
        let file = index_file
            .filter(|index| !inside_vault(root, index))
            .map(|index| {
                let mut name = index.as_os_str().to_owned();
                name.push(".history-made");
                PathBuf::from(name)
            });
        let made = Self {
            file,
            oids: Mutex::default(),
        };
        made.refresh();
        made
    }

    /// Reads the list again if it changed on disk; says whether it did.
    pub(super) fn refresh(&self) -> bool {
        let Some(file) = &self.file else {
            return false;
        };
        let len = fs::metadata(file).map_or(0, |meta| meta.len());
        let mut kept = self.oids.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.1 == len {
            return false;
        }
        let text = fs::read_to_string(file).unwrap_or_default();
        *kept = (text.lines().map(str::to_string).collect(), len);
        true
    }

    /// Notes `oid` as made by the app.
    pub(super) fn record(&self, oid: &str) -> Result<(), Error> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = OpenOptions::new().create(true).append(true).open(file)?;
        writeln!(out, "{oid}")?;
        let mut kept = self.oids.lock().unwrap_or_else(PoisonError::into_inner);
        kept.0.insert(oid.to_string());
        kept.1 = fs::metadata(file).map_or(0, |meta| meta.len());
        Ok(())
    }

    /// Whether the app made `oid`.
    pub(super) fn believes(&self, oid: &str) -> bool {
        self.oids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .contains(oid)
    }
}

/// Whether `file` lies inside the vault at `root` (judged by its folder,
/// which exists by the time history opens).
fn inside_vault(root: &Path, file: &Path) -> bool {
    let folder = file.parent().unwrap_or(file);
    match (fs::canonicalize(root), fs::canonicalize(folder)) {
        (Ok(root), Ok(folder)) => folder.starts_with(root),
        // Unsure where it is: not a place to trust.
        _ => true,
    }
}
