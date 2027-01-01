//! Finding programs a provider runs. An app opened from the Dock or a
//! launcher gets a short `PATH`, so the usual install places are searched
//! after it.

use {
    moonkit_host::{Environment, Policy},
    std::{
        ffi::{OsStr, OsString},
        path::{Path, PathBuf},
    },
};

/// Stop a child started in a dedicated process group, including SSH and credential helpers.
pub fn stop_group(child: &mut std::process::Child) {
    #[cfg(windows)]
    let _ = std::process::Command::new("taskkill.exe")
        .args(["/T", "/F", "/PID", &child.id().to_string()])
        .output();
    crate::process::kill_group(child);
    let _ = child.wait();
}

/// Inherited PATH first, then the user's and system installation folders.
pub fn search_path(path: Option<&OsStr>, home: Option<&Path>) -> OsString {
    Environment {
        path: path.map(OsStr::to_owned),
        home: home.map(Path::to_owned),
        ..Environment::default()
    }
    .search(Policy::Moonframe)
    .join()
    .unwrap_or_default()
}

// A supplied PATH may be filtered. Never consult the process PATH for it.
fn environment(path: Option<&OsStr>) -> Environment {
    Environment::from_env(|name| match name {
        "PATH" => path.map(OsStr::to_owned),
        _ => std::env::var_os(name),
    })
}

pub fn home() -> Option<PathBuf> {
    environment(None).home
}

pub fn default_search_path() -> OsString {
    Environment::current()
        .search(Policy::Moonframe)
        .join()
        .unwrap_or_default()
}

/// Only the Windows installer location, after the caller's own alternatives.
pub fn sheprd(program: &str) -> Option<PathBuf> {
    if !cfg!(windows) || program.contains(['/', '\\']) {
        return None;
    }
    environment(None).exact(Policy::Moonframe).resolve(program)
}

/// Look up a bare name only on the supplied PATH, which may exclude writable roots.
pub fn find(program: &str, path: &OsStr) -> Option<PathBuf> {
    Environment {
        path: Some(path.to_owned()),
        ..Environment::default()
    }
    .exact(Policy::Moonframe)
    .find(program)
}

/// Speech and ACP settings also allow paths like `./tool` or `bin/tool`
/// relative to each PATH entry. Restricted provider execution uses [`find`].
pub fn find_configured(program: &str, path: &OsStr) -> Option<PathBuf> {
    if !program.contains(['/', '\\']) {
        return find(program, path);
    }
    #[cfg(not(windows))]
    {
        std::env::split_paths(path)
            .map(|dir| dir.join(program))
            .find(|file| moonkit_host::is_executable(file))
    }
    #[cfg(windows)]
    {
        // Keep Moonkit's extension order within each directory.
        let program = Path::new(program);
        let parent = program.parent()?;
        let dirs = std::env::split_paths(path).map(|dir| dir.join(parent));
        find(
            program.file_name()?.to_str()?,
            &std::env::join_paths(dirs).ok()?,
        )
    }
}

/// Resolve alternatives in order, including absolute and home-relative paths.
pub fn first<'a>(places: impl IntoIterator<Item = &'a str>, path: &OsStr) -> Option<PathBuf> {
    environment(Some(path))
        .exact(Policy::Moonframe)
        .first(places)
}

pub fn first_installed<'a>(places: impl IntoIterator<Item = &'a str>) -> Option<PathBuf> {
    Environment::current()
        .search(Policy::Moonframe)
        .first(places)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::program::{Environment, OsStr, OsString, Path, PathBuf, find, first, search_path};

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
            Environment::from_env(move |name| {
                let found = set.iter().find(|(known, _)| *known == name);
                found.map(|(_, value)| OsString::from(value))
            })
            .home
        };
        let both = &[("HOME", "/h"), ("USERPROFILE", "/u")];
        assert_eq!(of(both), Some(PathBuf::from("/h")));
        let profile = cfg!(windows).then(|| PathBuf::from("/u"));
        assert_eq!(of(&[("USERPROFILE", "/u")]), profile);
        assert_eq!(of(&[("HOME", ""), ("USERPROFILE", "/u")]), profile);
        assert_eq!(of(&[]), None);
    }

    #[test]
    fn custom_path_is_verbatim_and_precedes_install_locations() {
        let custom = std::env::join_paths(["custom", "", "custom"]).unwrap();
        let home = Path::new("home");
        let path = search_path(Some(&custom), Some(home));
        let dirs: Vec<_> = std::env::split_paths(&path).collect();
        let mut expected: Vec<_> = std::env::split_paths(&custom).collect();
        for dir in [
            ".local/bin",
            ".cargo/bin",
            ".bun/bin",
            ".npm-global/bin",
            ".opencode/bin",
            ".volta/bin",
            ".claude/local",
            ".local/share/mise/shims",
            ".nix-profile/bin",
        ] {
            expected.push(home.join(dir));
        }
        #[cfg(unix)]
        expected.extend(
            [
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/run/current-system/sw/bin",
                "/usr/bin",
            ]
            .map(PathBuf::from),
        );
        assert_eq!(dirs, expected);
        assert!(find("cargo", OsStr::new("missing-directory")).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn explicit_choices_and_path_order_both_matter() {
        use std::os::unix::fs::symlink;
        let custom = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let fallback = home.path().join(".local/bin");
        std::fs::create_dir_all(&fallback).unwrap();
        let tool = custom.path().join("tool");
        let other = fallback.join("tool");
        symlink("/bin/sh", &tool).unwrap();
        symlink("/bin/sh", &other).unwrap();
        let path = search_path(Some(custom.path().as_os_str()), Some(home.path()));
        assert_eq!(first(["tool"], &path), Some(tool));
        assert_eq!(first([other.to_str().unwrap(), "tool"], &path), Some(other));
    }

    #[test]
    fn only_configured_commands_search_relative_to_path_entries() {
        let root = tempfile::tempdir().unwrap();
        let first_dir = root.path().join("one");
        let second_dir = root.path().join("two");
        let path = std::env::join_paths([&first_dir, &second_dir]).unwrap();
        for dir in [&first_dir, &second_dir] {
            std::fs::create_dir_all(dir.join("tools")).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink("/bin/sh", dir.join("tools/run")).unwrap();
            #[cfg(windows)]
            std::fs::write(dir.join("tools/run.cmd"), "@exit /b 0").unwrap();
        }
        let expected = first_dir.join(if cfg!(windows) {
            "tools/run.cmd"
        } else {
            "tools/run"
        });
        for command in ["tools/run", "./tools/run"] {
            assert_eq!(
                crate::program::find_configured(command, &path),
                Some(expected.clone())
            );
            assert_eq!(find(command, &path), None);
            assert_eq!(first([command], &path), None);
        }
        #[cfg(windows)]
        assert_eq!(
            crate::program::find_configured(r"tools\run", &path),
            Some(expected)
        );
        assert_eq!(
            crate::program::find_configured("tools/missing", &path),
            None
        );
    }

    #[cfg(windows)]
    #[test]
    fn directory_precedence_comes_before_windows_extension_preference() {
        let custom = tempfile::tempdir().unwrap();
        let fallback = tempfile::tempdir().unwrap();
        let path = std::env::join_paths([custom.path(), fallback.path()]).unwrap();
        let cmd = custom.path().join("tool.cmd");
        let exe = custom.path().join("tool.exe");
        std::fs::write(&cmd, "@exit /b 0").unwrap();
        std::fs::copy(
            std::env::current_exe().unwrap(),
            fallback.path().join("tool.exe"),
        )
        .unwrap();
        assert_eq!(find("tool", &path), Some(cmd));
        std::fs::rename(fallback.path().join("tool.exe"), &exe).unwrap();
        assert_eq!(find("tool", &path), Some(exe));
    }

    #[test]
    #[ignore = "run optimized with --ignored --nocapture"]
    fn measure_program_lookup() {
        let path = std::env::join_paths([
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ])
        .unwrap();
        let start = std::time::Instant::now();
        for _ in 0..5000 {
            let expanded = search_path(Some(&path), Some(Path::new("home")));
            std::hint::black_box(first(["moonframe-missing-tool"], &expanded));
        }
        eprintln!("expand and miss: {:?}/lookup", start.elapsed() / 5000);

        #[cfg(unix)]
        {
            let path = OsStr::new("one:two:three:/bin");
            let start = std::time::Instant::now();
            for _ in 0..5000 {
                std::hint::black_box(crate::program::find_configured("./sh", path));
            }
            eprintln!("configured command: {:?}/lookup", start.elapsed() / 5000);
        }
    }
}
