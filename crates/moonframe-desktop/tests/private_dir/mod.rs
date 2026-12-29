//! A folder for a test's private files.

/// A new folder only this user can change, whatever their umask: one that
/// lets the group write is refused for drafts and sessions.
pub fn private_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(dir.path(), mode).unwrap();
    }
    dir
}
