//! A move-aside conditional replacement, as in moonframe-docs. Here even
//! restoration must be exclusive. A swap followed by an unconditional
//! swap back can displace a second writer racing the rollback.

#[cfg(any(windows, test))]
mod windows;

#[cfg(windows)]
pub(super) use windows::run;

#[cfg(any(target_os = "macos", target_os = "linux"))]
use {
    crate::{
        source_files::{CommitError, files},
        window_agent::proposal::ApprovedPatch,
    },
    moonframe_core::MAX_SOURCE,
    rustix::{
        fs::{self, FileType, Mode, OFlags, RenameFlags},
        io::Errno,
    },
    std::{
        ffi::OsStr,
        fs::File,
        io::Write,
        os::fd::OwnedFd,
        path::{Component, Path},
    },
};

#[cfg(any(target_os = "macos", target_os = "linux"))]
const MODULE: &str = "main.luau";
#[cfg(any(target_os = "macos", target_os = "linux"))]
const CANDIDATE: &str = "approved";
#[cfg(any(target_os = "macos", target_os = "linux"))]
const PREVIOUS: &str = "previous";

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(super) fn run(app: &Path, owner: &str, patch: ApprovedPatch) -> Result<(), CommitError> {
    if owner != patch.owner() {
        return Err(CommitError::Denied);
    }
    let folder = destination(app, owner)?;
    let (name, target) = match owner.strip_prefix("component:") {
        Some(component) => {
            if patch.source().is_none() {
                return Err(CommitError::Denied);
            }
            (format!("{component}.luau"), app.join("components"))
        },
        None => (MODULE.to_owned(), app.join("mods").join(owner)),
    };
    if let Some(path) = patch.source()
        && path.canonicalize().map_err(|_| CommitError::Conflict)? != target.join(&name)
    {
        return Err(CommitError::Denied);
    }
    let before = read(&folder, &name)?;
    let after = patch.apply_to(&before).map_err(|_| CommitError::Conflict)?;
    Pending::stage(folder, name, before, after)?.publish(app, owner)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn directory(parent: &OwnedFd, name: &OsStr) -> Result<OwnedFd, CommitError> {
    fs::openat(
        parent,
        name,
        OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW,
        Mode::empty(),
    )
    .map_err(|_| CommitError::Denied)
}

// The host selects a private tree. Pin every component through the module,
// so a symlink in a disposable copy cannot lead back into the checkout.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn destination(app: &Path, owner: &str) -> Result<OwnedFd, CommitError> {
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
    let mut dir = fs::open(
        "/",
        OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| CommitError::Denied)?;
    for part in app.components().skip(1) {
        let Component::Normal(name) = part else {
            return Err(CommitError::Denied);
        };
        if name.eq_ignore_ascii_case(".git") {
            return Err(CommitError::Denied);
        }
        dir = directory(&dir, name)?;
    }
    if component.is_some() {
        return directory(&dir, OsStr::new("components"));
    }
    let mods = directory(&dir, OsStr::new("mods"))?;
    directory(&mods, OsStr::new(owner))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn read(folder: &OwnedFd, name: &str) -> Result<String, CommitError> {
    let file = fs::openat(
        folder,
        name,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(|error| match error {
        Errno::NOENT => CommitError::Conflict,
        _ => CommitError::Denied,
    })?;
    let stat = fs::fstat(&file).map_err(|_| CommitError::Io)?;
    if stat.st_nlink != 1 || !FileType::from_raw_mode(stat.st_mode).is_file() {
        return Err(CommitError::Denied);
    }
    files::read_text(File::from(file)).map_err(|_| CommitError::Conflict)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn exclusive(from: &OwnedFd, name: &str, to: &OwnedFd, dest: &str) -> Result<(), CommitError> {
    fs::renameat_with(from, name, to, dest, RenameFlags::NOREPLACE).map_err(|error| match error {
        Errno::EXIST | Errno::NOENT => CommitError::Conflict,
        Errno::INVAL | Errno::NOTSUP | Errno::NOSYS => CommitError::Unsupported,
        _ => CommitError::Io,
    })
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
struct Pending {
    target: String,
    folder: OwnedFd,
    private: OwnedFd,
    before: String,
    after: String,
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl Pending {
    fn stage(
        folder: OwnedFd,
        target: String,
        before: String,
        after: String,
    ) -> Result<Self, CommitError> {
        if after.len() > MAX_SOURCE {
            return Err(CommitError::Denied);
        }
        let name = files::temporary_name(OsStr::new(&target));
        fs::mkdirat(&folder, &name, Mode::RWXU).map_err(|_| CommitError::Io)?;
        let private = directory(&folder, &name)?;
        let file = fs::openat(
            &private,
            CANDIDATE,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(|_| CommitError::Io)?;
        File::from(file)
            .write_all(after.as_bytes())
            .map_err(|_| CommitError::Io)?;
        Ok(Self {
            target,
            folder,
            private,
            before,
            after,
        })
    }

    fn publish(self, app: &Path, owner: &str) -> Result<(), CommitError> {
        // A pinned directory can be moved while the worker is staging.
        let held = fs::fstat(&self.folder).map_err(|_| CommitError::Io)?;
        let current = fs::fstat(destination(app, owner)?).map_err(|_| CommitError::Io)?;
        if (held.st_dev, held.st_ino) != (current.st_dev, current.st_ino) {
            return Err(CommitError::Conflict);
        }
        if read(&self.private, CANDIDATE)? != self.after {
            return Err(CommitError::Conflict);
        }
        exclusive(&self.folder, &self.target, &self.private, PREVIOUS)?;
        self.finish()
    }

    fn finish(self) -> Result<(), CommitError> {
        // Check what actually came out of the slot. The path is briefly
        // absent. A writer filling it first wins, even during recovery.
        // Keep the displaced inode for late writes via an open descriptor.
        let checked = read(&self.private, PREVIOUS).and_then(|displaced| {
            if displaced != self.before {
                return Err(CommitError::Conflict);
            }
            exclusive(&self.private, CANDIDATE, &self.folder, &self.target)
        });
        if let Err(error) = checked {
            exclusive(&self.private, PREVIOUS, &self.folder, &self.target)
                .map_err(|_| CommitError::Recovery)?;
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
#[allow(clippy::unwrap_used)]
mod tests;
