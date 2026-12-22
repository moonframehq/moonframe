//! Cross-platform (Windows) move-aside conditional replacement for reviewed
//! source commits. Uses pure safe `std::fs` + `std::os::windows::fs` metadata
//! and open flags (no `unsafe`):
//! - Walks every path component from root through the target directory,
//!   refusing `..`, `.git`, symlinks, and Windows reparse points (junctions /
//!   mount points).
//! - Stages candidate bytes in a fresh private `.devtools` subdirectory.
//! - Moves the target aside into `previous`, verifies displaced bytes against
//!   the exact reviewed baseline, and publishes via atomic no-replace
//!   `fs::hard_link` so a competing writer is never overwritten (even during
//!   rollback, returning [CommitError::Recovery] with `previous` intact).

use {
    crate::{
        source_files::{CommitError, files},
        window_agent::proposal::ApprovedPatch,
    },
    moonframe_core::MAX_SOURCE,
    std::{
        ffi::OsStr,
        fs::{self, File, Metadata, OpenOptions},
        io::{self, ErrorKind, Write},
        path::{Component, Path, PathBuf},
    },
};

const MODULE: &str = "main.luau";
const CANDIDATE: &str = "approved";
const PREVIOUS: &str = "previous";

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
#[cfg(windows)]
const FILE_READ_ATTRIBUTES: u32 = 0x0080;
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
#[cfg(windows)]
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
#[cfg(windows)]
const FILE_SHARE_READ: u32 = 0x0000_0001;
#[cfg(windows)]
const FILE_SHARE_WRITE: u32 = 0x0000_0002;

pub(in crate::source_files) fn run(
    app: &Path,
    owner: &str,
    patch: ApprovedPatch,
) -> Result<(), CommitError> {
    if owner != patch.owner() {
        return Err(CommitError::Denied);
    }
    let (folder, dir_locks) = destination(app, owner)?;
    let (name, target_dir) = match owner.strip_prefix("component:") {
        Some(component) => {
            if patch.source().is_none() {
                return Err(CommitError::Denied);
            }
            (format!("{component}.luau"), app.join("components"))
        },
        None => (MODULE.to_owned(), app.join("mods").join(owner)),
    };
    if let Some(path) = patch.source()
        && path.canonicalize().map_err(|_| CommitError::Conflict)? != target_dir.join(&name)
    {
        return Err(CommitError::Denied);
    }
    let before = read_regular_file(&folder.join(&name))?;
    let after = patch.apply_to(&before).map_err(|_| CommitError::Conflict)?;
    Pending::stage(folder, dir_locks, name, before, after)?.publish(app, owner)
}

fn is_reparse_or_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Verify `path` is a real non-reparse directory. On Windows, opens and retains
/// a directory handle without `FILE_SHARE_DELETE` so no other process can
/// rename, delete, or replace the directory (or swap it for a junction) while
/// the handle stays alive.
fn lock_dir_node(path: &Path) -> Result<Option<File>, CommitError> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        let dir = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(path)
            .map_err(|_| CommitError::Denied)?;
        let meta = dir.metadata().map_err(|_| CommitError::Denied)?;
        if is_reparse_or_link(&meta) || !meta.is_dir() {
            return Err(CommitError::Denied);
        }
        Ok(Some(dir))
    }
    #[cfg(not(windows))]
    {
        verify_dir_node(path)?;
        Ok(None)
    }
}

fn verify_dir_node(path: &Path) -> Result<(), CommitError> {
    let meta = fs::symlink_metadata(path).map_err(|_| CommitError::Denied)?;
    if is_reparse_or_link(&meta) || !meta.is_dir() {
        return Err(CommitError::Denied);
    }
    Ok(())
}

fn verify_file_node(path: &Path) -> Result<(), CommitError> {
    let meta = fs::symlink_metadata(path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => CommitError::Conflict,
        _ => CommitError::Denied,
    })?;
    if is_reparse_or_link(&meta) || !meta.is_file() {
        return Err(CommitError::Denied);
    }
    Ok(())
}

fn open_regular_readonly(path: &Path) -> Result<File, CommitError> {
    verify_file_node(path)?;
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt as _;
        OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
    };
    #[cfg(not(windows))]
    let file = OpenOptions::new().read(true).open(path);
    let file = file.map_err(|error| match error.kind() {
        ErrorKind::NotFound => CommitError::Conflict,
        _ => CommitError::Denied,
    })?;
    let meta = file.metadata().map_err(|_| CommitError::Io)?;
    if is_reparse_or_link(&meta) || !meta.is_file() {
        return Err(CommitError::Denied);
    }
    Ok(file)
}

fn read_regular_file(path: &Path) -> Result<String, CommitError> {
    let file = open_regular_readonly(path)?;
    files::read_text(file).map_err(|_| CommitError::Conflict)
}

fn destination(app: &Path, owner: &str) -> Result<(PathBuf, Vec<File>), CommitError> {
    let temp = std::env::temp_dir()
        .canonicalize()
        .map_err(|_| CommitError::Denied)?;
    let component = owner.strip_prefix("component:");
    let name = component.unwrap_or(owner);
    if owner == moonframe_core::SHELL
        || name.contains(':')
        || !moonframe_core::entries::module_name(name)
        || temp.parent().is_none()
        || !app.starts_with(&temp)
        || app == temp
        || crate::installed().is_some_and(|install| install.holds(app))
    {
        return Err(CommitError::Denied);
    }
    let mut cursor = PathBuf::new();
    let mut locks = Vec::new();
    let mut saw_root = false;
    for part in app.components() {
        match part {
            Component::Prefix(prefix) => {
                cursor.push(prefix.as_os_str());
            },
            Component::RootDir => {
                cursor.push(part.as_os_str());
                saw_root = true;
            },
            Component::Normal(segment) => {
                let bytes = segment.as_encoded_bytes();
                if segment.eq_ignore_ascii_case(".git")
                    || segment == "."
                    || segment == ".."
                    || bytes.iter().any(|&b| b == b'/' || b == b'\\')
                {
                    return Err(CommitError::Denied);
                }
                cursor.push(segment);
                if saw_root && let Some(lock) = lock_dir_node(&cursor)? {
                    locks.push(lock);
                }
            },
            Component::CurDir | Component::ParentDir => return Err(CommitError::Denied),
        }
    }
    if !saw_root {
        return Err(CommitError::Denied);
    }
    if component.is_some() {
        cursor.push("components");
        if let Some(lock) = lock_dir_node(&cursor)? {
            locks.push(lock);
        }
        return Ok((cursor, locks));
    }
    cursor.push("mods");
    if let Some(lock) = lock_dir_node(&cursor)? {
        locks.push(lock);
    }
    cursor.push(owner);
    if let Some(lock) = lock_dir_node(&cursor)? {
        locks.push(lock);
    }
    Ok((cursor, locks))
}

fn map_exclusive_error(error: &io::Error) -> CommitError {
    match error.kind() {
        ErrorKind::AlreadyExists | ErrorKind::NotFound => CommitError::Conflict,
        ErrorKind::Unsupported => CommitError::Unsupported,
        _ => CommitError::Io,
    }
}

/// Atomic no-replace file placement using `fs::hard_link` + unlink of `from`.
/// Fails with [CommitError::Conflict] if `to` already exists or `from` vanished.
fn exclusive_place(from: &Path, to: &Path) -> Result<(), CommitError> {
    fs::hard_link(from, to).map_err(|error| map_exclusive_error(&error))?;
    let _ = fs::remove_file(from);
    Ok(())
}

fn move_aside(from: &Path, to: &Path) -> Result<(), CommitError> {
    if fs::symlink_metadata(to).is_ok() {
        return Err(CommitError::Conflict);
    }
    fs::rename(from, to).map_err(|error| match error.kind() {
        ErrorKind::NotFound | ErrorKind::AlreadyExists | ErrorKind::PermissionDenied => {
            CommitError::Conflict
        },
        _ => CommitError::Io,
    })
}

struct Pending {
    target: String,
    folder: PathBuf,
    private: PathBuf,
    /// Non-delete-shared Windows directory handles pinning every walked
    /// directory from root through `folder` and `private` against concurrent
    /// rename, deletion, or junction replacement during publication.
    _dir_locks: Vec<File>,
    before: String,
    after: String,
}

impl Pending {
    fn stage(
        folder: PathBuf,
        mut dir_locks: Vec<File>,
        target: String,
        before: String,
        after: String,
    ) -> Result<Self, CommitError> {
        if after.len() > MAX_SOURCE {
            return Err(CommitError::Denied);
        }
        let name = files::temporary_name(OsStr::new(&target));
        let private = folder.join(&name);
        fs::create_dir(&private).map_err(|_| CommitError::Io)?;
        if let Some(lock) = lock_dir_node(&private)? {
            dir_locks.push(lock);
        }
        let candidate = private.join(CANDIDATE);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
            .map_err(|_| CommitError::Io)?;
        file.write_all(after.as_bytes())
            .map_err(|_| CommitError::Io)?;
        file.flush().map_err(|_| CommitError::Io)?;
        Ok(Self {
            target,
            folder,
            private,
            _dir_locks: dir_locks,
            before,
            after,
        })
    }

    fn publish(self, app: &Path, owner: &str) -> Result<(), CommitError> {
        // Re-walk the full path to detect symlink/reparse swaps or replaced directories.
        let (current, _recheck_locks) = destination(app, owner)?;
        if current != self.folder {
            return Err(CommitError::Conflict);
        }
        // If `self.folder` was moved away and recreated at the same path,
        // `self.private` no longer exists here.
        verify_dir_node(&self.private).map_err(|_| CommitError::Conflict)?;
        if read_regular_file(&self.private.join(CANDIDATE))? != self.after {
            return Err(CommitError::Conflict);
        }
        let target_path = self.folder.join(&self.target);
        verify_file_node(&target_path)?;
        move_aside(&target_path, &self.private.join(PREVIOUS))?;
        self.finish()
    }

    fn finish(self) -> Result<(), CommitError> {
        let target_path = self.folder.join(&self.target);
        let previous_path = self.private.join(PREVIOUS);
        let candidate_path = self.private.join(CANDIDATE);
        let checked = read_regular_file(&previous_path).and_then(|displaced| {
            if displaced != self.before {
                return Err(CommitError::Conflict);
            }
            exclusive_place(&candidate_path, &target_path)
        });
        if let Err(error) = checked {
            exclusive_place(&previous_path, &target_path).map_err(|_| CommitError::Recovery)?;
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        super::*,
        crate::window_agent::proposal::module::ModuleReview,
        moonframe_core::{CaptureGrant, Workspace},
        tempfile::TempDir,
    };

    const OWNER: &str = "document";
    const SOURCE: &str = r#"return mod { view = function() return ui.text "before" end }"#;
    const UPDATED: &str = r#"return mod { view = function() return ui.text "after" end }"#;
    const OTHER: &str = "-- competing edit";

    struct Project {
        _dir: TempDir,
        root: PathBuf,
        target: PathBuf,
    }

    impl Project {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let folder = root.join("mods").join(OWNER);
            fs::create_dir_all(&folder).unwrap();
            let target = folder.join(MODULE);
            fs::write(&target, SOURCE).unwrap();
            Self {
                _dir: dir,
                root,
                target,
            }
        }

        fn stage(&self, after: &str) -> Pending {
            let (folder, dir_locks) = destination(&self.root, OWNER).unwrap();
            let before = read_regular_file(&folder.join(MODULE)).unwrap();
            Pending::stage(folder, dir_locks, MODULE.into(), before, after.into()).unwrap()
        }

        fn private(&self) -> PathBuf {
            self.target
                .parent()
                .unwrap()
                .read_dir()
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|entry| entry.extension().is_some_and(|ext| ext == "devtools"))
                .unwrap()
        }
    }

    fn replace(path: &Path, text: &str) {
        let next = path.with_extension("other");
        fs::write(&next, text).unwrap();
        fs::rename(next, path).unwrap();
    }

    #[test]
    fn windows_engine_publishes_and_preserves_previous() {
        let app = Project::new();
        let pending = app.stage(UPDATED);
        pending.publish(&app.root, OWNER).unwrap();
        assert_eq!(fs::read_to_string(&app.target).unwrap(), UPDATED);
        assert_eq!(
            fs::read_to_string(app.private().join(PREVIOUS)).unwrap(),
            SOURCE
        );
    }

    #[test]
    fn windows_engine_refuses_git_escapes_and_bad_owners() {
        let app = Project::new();
        for owner in ["", ".", "..", "a/b", ".git", "shell", "doc#2", "a:b"] {
            assert_eq!(
                destination(&app.root, owner).unwrap_err(),
                CommitError::Denied
            );
        }
        let temp = std::env::temp_dir().canonicalize().unwrap();
        assert_eq!(destination(&temp, OWNER).unwrap_err(), CommitError::Denied);
        // Construct raw unnormalized traversal paths directly via OsString so
        // Windows `Path::join` on verbatim `\\?\` roots cannot lexically fold
        // `mods/..` away before `destination` inspects the path.
        for suffix in [
            format!(
                "{}mods{}..",
                std::path::MAIN_SEPARATOR,
                std::path::MAIN_SEPARATOR
            ),
            format!("{}mods/..", std::path::MAIN_SEPARATOR),
        ] {
            let mut raw = app.root.as_os_str().to_os_string();
            raw.push(suffix);
            assert_eq!(
                destination(Path::new(&raw), OWNER).unwrap_err(),
                CommitError::Denied
            );
        }
        let git_root = app.root.join(".git");
        fs::create_dir_all(git_root.join("mods").join(OWNER)).unwrap();
        assert_eq!(
            destination(&git_root, OWNER).unwrap_err(),
            CommitError::Denied
        );
    }

    #[cfg(unix)]
    #[test]
    fn windows_engine_refuses_symlinks_in_path_and_target() {
        use std::os::unix::fs::symlink;
        let app = Project::new();
        let outside = Project::new();
        fs::remove_file(&app.target).unwrap();
        symlink(&outside.target, &app.target).unwrap();
        assert_eq!(read_regular_file(&app.target), Err(CommitError::Denied));
        fs::remove_file(&app.target).unwrap();
        let mods = app.root.join("mods");
        fs::remove_dir_all(&mods).unwrap();
        symlink(outside.root.join("mods"), &mods).unwrap();
        assert_eq!(
            destination(&app.root, OWNER).unwrap_err(),
            CommitError::Denied
        );
        assert_eq!(fs::read_to_string(&outside.target).unwrap(), SOURCE);
    }

    #[test]
    fn windows_engine_detects_replacement_after_staging_and_restores() {
        let app = Project::new();
        let pending = app.stage(UPDATED);
        replace(&app.target, OTHER);
        assert_eq!(
            pending.publish(&app.root, OWNER),
            Err(CommitError::Conflict)
        );
        assert_eq!(fs::read_to_string(&app.target).unwrap(), OTHER);
    }

    #[test]
    fn windows_engine_preserves_competitor_and_previous_on_recovery() {
        let app = Project::new();
        let pending = app.stage(UPDATED);
        move_aside(&app.target, &pending.private.join(PREVIOUS)).unwrap();
        fs::write(&app.target, "newest-competitor").unwrap();
        assert_eq!(pending.finish(), Err(CommitError::Recovery));
        assert_eq!(
            fs::read_to_string(&app.target).unwrap(),
            "newest-competitor"
        );
        assert_eq!(
            fs::read_to_string(app.private().join(PREVIOUS)).unwrap(),
            SOURCE
        );
    }

    #[test]
    fn windows_engine_detects_moved_module_and_tampered_candidate() {
        let app = Project::new();
        let pending = app.stage(UPDATED);
        replace(&app.private().join(CANDIDATE), OTHER);
        assert_eq!(
            pending.publish(&app.root, OWNER),
            Err(CommitError::Conflict)
        );
        assert_eq!(fs::read_to_string(&app.target).unwrap(), SOURCE);

        let pending = app.stage(UPDATED);
        let folder = app.target.parent().unwrap();
        let moved = folder.with_file_name("moved");
        #[cfg(windows)]
        {
            // Held non-delete-shared directory handles prevent renaming or
            // replacing `folder` while `pending` is alive.
            assert!(fs::rename(folder, &moved).is_err());
            drop(pending);
            assert_eq!(fs::read_to_string(&app.target).unwrap(), SOURCE);
        }
        #[cfg(not(windows))]
        {
            fs::rename(folder, &moved).unwrap();
            fs::create_dir(folder).unwrap();
            fs::write(&app.target, SOURCE).unwrap();
            assert_eq!(
                pending.publish(&app.root, OWNER),
                Err(CommitError::Conflict)
            );
            assert_eq!(fs::read_to_string(moved.join(MODULE)).unwrap(), SOURCE);
            assert_eq!(fs::read_to_string(&app.target).unwrap(), SOURCE);
        }
    }

    #[test]
    fn windows_engine_run_enforces_owner_source_pin_and_baseline_bytes() {
        let app = Project::new();
        fs::write(
            app.root.join(MODULE),
            r#"return mod { view = function() return ui.mount "document" end }"#,
        )
        .unwrap();
        let ws = Workspace::open(app.root.as_path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let grant = CaptureGrant {
            owner: OWNER,
            inputs: &[],
        };
        let approve = |after: &str| {
            let rev = ws.component_revision(OWNER, grant).unwrap();
            let draw = ws.capture_component(OWNER, &rev, grant).unwrap();
            ModuleReview::new(&draw, OWNER, SOURCE, after)
                .unwrap()
                .approve(&ws, grant, SOURCE)
                .unwrap()
        };
        // Wrong owner rejected.
        assert_eq!(
            run(&app.root, "other", approve(UPDATED)),
            Err(CommitError::Denied)
        );
        // Disk drift rejected before publish.
        let patch = approve(UPDATED);
        fs::write(&app.target, OTHER).unwrap();
        assert_eq!(run(&app.root, OWNER, patch), Err(CommitError::Conflict));
        assert_eq!(fs::read_to_string(&app.target).unwrap(), OTHER);
        // Exact baseline succeeds end to end.
        fs::write(&app.target, SOURCE).unwrap();
        run(&app.root, OWNER, approve(UPDATED)).unwrap();
        assert_eq!(fs::read_to_string(&app.target).unwrap(), UPDATED);
    }
}
