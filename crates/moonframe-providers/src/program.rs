//! Finding programs a provider runs. An app opened from the Dock or a
//! launcher gets a short `PATH`, so the usual install places are searched
//! after it.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// Where programs install themselves besides `PATH`, under the home
/// folder: the herdr-core installer, cargo, bun, npm, opencode, volta,
/// Claude, mise and Nix.
const USER_DIRS: [&str; 9] = [
    ".local/bin",
    ".cargo/bin",
    ".bun/bin",
    ".npm-global/bin",
    ".opencode/bin",
    ".volta/bin",
    ".claude/local",
    ".local/share/mise/shims",
    ".nix-profile/bin",
];
#[cfg(unix)]
const SYSTEM_DIRS: [&str; 4] = [
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/run/current-system/sw/bin",
    "/usr/bin",
];
#[cfg(not(unix))]
const SYSTEM_DIRS: [&str; 0] = [];

/// `path`'s folders, then the user and system folders programs install to,
/// as a `PATH`-style list.
pub fn search_path(path: Option<&OsStr>, home: Option<&Path>) -> OsString {
    let mut dirs: Vec<PathBuf> = path
        .map(std::env::split_paths)
        .into_iter()
        .flatten()
        .collect();
    dirs.extend(
        home.into_iter()
            .flat_map(|home| USER_DIRS.iter().map(|dir| home.join(dir))),
    );
    dirs.extend(SYSTEM_DIRS.iter().map(PathBuf::from));
    std::env::join_paths(dirs).unwrap_or_default()
}

/// The user's folder: `HOME`, else on Windows, which sets none, the profile's.
pub fn home() -> Option<PathBuf> {
    home_of(|name| std::env::var_os(name))
}

fn home_of(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name| var(name).filter(|value| !value.is_empty());
    set("HOME")
        .or_else(|| set("USERPROFILE").filter(|_| cfg!(windows)))
        .map(PathBuf::from)
}

/// [`search_path`] from this process's `PATH` and `HOME`.
pub fn default_search_path() -> OsString {
    search_path(std::env::var_os("PATH").as_deref(), home().as_deref())
}

/// `program` where Sheprd's Windows installer puts it, if it is there.
pub fn sheprd(program: &str) -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows))?;
    // Its folder keeps the name Sheprd had.
    let folder = Path::new(&local).join("Programs").join("Herdr UI");
    executable(&folder, program)
}

/// The first executable named `program` in a `PATH`-style list.
pub fn find(program: &str, path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path).find_map(|dir| executable(&dir, program))
}

/// The first of `places` that is there: each a whole path, one from the
/// user's folder (`~/…`), or a name to look for in `path`, a `PATH`-style
/// list. Sheprd's own programs are found where its Windows installer puts
/// them too.
pub fn first<'a>(places: impl IntoIterator<Item = &'a str>, path: &OsStr) -> Option<PathBuf> {
    let at = |place: &Path| executable(place.parent()?, place.file_name()?.to_str()?);
    places.into_iter().find_map(|place| {
        if let Some(rest) = place.strip_prefix("~/") {
            return at(&home()?.join(rest));
        }
        if Path::new(place).is_absolute() {
            return at(Path::new(place));
        }
        // A path from who knows where is no name.
        if place.contains(['/', '\\']) {
            return None;
        }
        find(place, path).or_else(|| sheprd(place))
    })
}

/// [`first`] in this process's own search path.
pub fn first_installed<'a>(places: impl IntoIterator<Item = &'a str>) -> Option<PathBuf> {
    first(places, &default_search_path())
}

#[cfg(unix)]
fn executable(dir: &Path, program: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let candidate = dir.join(program);
    let metadata = candidate.metadata().ok()?;
    (metadata.is_file() && metadata.permissions().mode() & 0o111 != 0).then_some(candidate)
}

#[cfg(windows)]
fn executable(dir: &Path, program: &str) -> Option<PathBuf> {
    ["exe", "cmd", "bat"]
        .iter()
        .map(|extension| dir.join(program).with_extension(extension))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_first_program_there_is_taken() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        for (name, mode) in [("tool", 0o755), ("notes", 0o644)] {
            let file = dir.path().join(name);
            std::fs::write(&file, "").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        let (path, tool) = (dir.path().as_os_str(), dir.path().join("tool"));
        let found = |places: &[&str]| first(places.iter().copied(), path);
        assert_eq!(found(&["/nowhere/tool", "tool"]), Some(tool.clone()));
        assert_eq!(found(&[tool.to_str().unwrap()]), Some(tool));
        for none in ["notes", "./tool", "~/no such tool"] {
            assert_eq!(found(&[none]), None, "{none}");
        }
    }

    #[test]
    fn a_home_is_found_where_windows_keeps_it() {
        let of = |set: &'static [(&str, &str)]| {
            home_of(move |name| {
                let found = set.iter().find(|(known, _)| *known == name);
                found.map(|(_, value)| OsString::from(value))
            })
        };
        let both = &[("HOME", "/h"), ("USERPROFILE", "/u")];
        assert_eq!(of(both), Some(PathBuf::from("/h")));
        let profile = cfg!(windows).then(|| PathBuf::from("/u"));
        assert_eq!(of(&[("USERPROFILE", "/u")]), profile);
        assert_eq!(of(&[("HOME", ""), ("USERPROFILE", "/u")]), profile);
        assert_eq!(of(&[]), None);
    }
}
