//! Resolve the stdio program on the thread preparing the agent's servers.

use std::path::PathBuf;

pub(super) fn current() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "linux")]
    if let Some(helper) = bundled(&exe) {
        return Ok(helper);
    }
    Ok(exe)
}

// Like the bundled sheprd-acp, this ships in the app's own resources and
// updates with them. Never search the chat's cwd, PATH or a shared bin.
#[cfg(target_os = "linux")]
fn bundled(exe: &std::path::Path) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt as _;

    let prefix = exe.parent()?.parent()?;
    if exe != prefix.join("bin/moonframe-simple") {
        return None;
    }
    let host = exe.symlink_metadata().ok()?;
    let share = prefix.join("share");
    let resources = share.join("moonframe-simple");
    let path = resources.join("moonframe-mcp");
    // The helper receives a chat's pass file. Require a real executable
    // owned by the same installer, without links or group/other write access
    // from the install prefix down. Fall back for shared, writable prefixes.
    for part in [prefix, &share, &resources, &path] {
        let meta = part.symlink_metadata().ok()?;
        if meta.uid() != host.uid() || meta.mode() & 0o022 != 0 || meta.is_symlink() {
            return None;
        }
    }
    if !path.is_file() {
        return None;
    }
    rustix::fs::access(&path, rustix::fs::Access::EXEC_OK).ok()?;
    Some(path)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use {
        super::bundled,
        std::{
            fs, io,
            os::unix::fs::{PermissionsExt as _, symlink},
        },
    };

    #[test]
    fn only_the_installed_executable_can_receive_the_chat() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let exe = root.path().join("bin/moonframe-simple");
        let share = root.path().join("share");
        let resources = share.join("moonframe-simple");
        let helper = resources.join("moonframe-mcp");
        fs::create_dir(root.path().join("bin"))?;
        fs::create_dir_all(&resources)?;
        fs::write(&exe, "")?;
        for path in [root.path(), &exe, &share, &resources] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        assert_eq!(bundled(&exe), None);
        fs::write(&helper, "")?;
        for mode in [0o644, 0o757, 0o775] {
            fs::set_permissions(&helper, fs::Permissions::from_mode(mode))?;
            assert_eq!(bundled(&exe), None);
        }
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o755))?;
        assert_eq!(bundled(&exe).as_ref(), Some(&helper));
        assert_eq!(bundled(&exe.with_file_name("moonframe")), None);
        for dir in [root.path(), &share, &resources] {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o775))?;
            assert_eq!(bundled(&exe), None);
            fs::set_permissions(dir, fs::Permissions::from_mode(0o755))?;
        }
        fs::rename(&helper, resources.join("other"))?;
        symlink("other", &helper)?;
        assert_eq!(bundled(&exe), None);
        fs::remove_file(&helper)?;
        fs::rename(resources.join("other"), &helper)?;
        fs::rename(&resources, share.join("other"))?;
        symlink("other", &resources)?;
        assert_eq!(bundled(&exe), None);
        Ok(())
    }
}
