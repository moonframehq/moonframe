//! Launches from Explorer can lack HOME and npm's global shim directory.
use std::{
    env,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn helper(program: &Path) -> Command {
    let mut command = Command::new(program);
    if env::var_os("HOME").is_none_or(|value| value.is_empty())
        && let Some(home) = moonframe_providers::program::home()
    {
        command.env("HOME", home);
    }
    command
}

pub(crate) fn search_path(path: Option<&OsStr>, home: Option<&Path>) -> OsString {
    let base = moonframe_providers::program::search_path(path, home);
    with_npm(&base, env::var_os("APPDATA").map(PathBuf::from))
}

fn with_npm(base: &OsStr, roaming: Option<PathBuf>) -> OsString {
    // Inventory and spawn must agree. Never run a helper or agent found
    // via an empty or relative entry in an agent-controlled directory.
    let mut dirs: Vec<_> = env::split_paths(base)
        .filter(|dir| dir.is_absolute())
        .collect();
    if let Some(folder) = roaming
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("npm"))
        && !dirs.contains(&folder)
    {
        dirs.push(folder);
    }
    env::join_paths(dirs).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_search_keeps_explicit_installations_first() {
        let roaming = PathBuf::from(r"C:\Users\A B\AppData\Roaming");
        let path = with_npm(OsStr::new(r"C:\tools;;.\local"), Some(roaming.clone()));
        assert_eq!(env::split_paths(&path).collect::<Vec<_>>(), [
            PathBuf::from(r"C:\tools"),
            roaming.join("npm")
        ]);
        assert_eq!(with_npm(&path, Some(roaming)), path);
    }

    #[test]
    fn only_helpers_beside_the_exe_are_shipped() {
        let app = Path::new(r"C:\Program Files\Simple\Simple.exe");
        let shipped = super::super::shipped(Some(app));
        assert_eq!(shipped.first(), Some(&app.with_file_name("sheprd-acp.exe")));
        assert!(shipped.iter().all(|path| path.parent() == app.parent()));
    }
}
