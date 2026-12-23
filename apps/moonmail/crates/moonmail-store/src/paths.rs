//! Where Moonmail keeps its files when no folder is named.
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

fn non_empty_env(get: &impl Fn(&str) -> Option<OsString>, key: &str) -> Option<PathBuf> {
    get(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn resolve_home_dir(os: &str, get: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if os == "windows" {
        non_empty_env(&get, "USERPROFILE")
            .or_else(|| non_empty_env(&get, "HOME"))
            .or_else(|| {
                let drive = get("HOMEDRIVE").filter(|value| !value.is_empty())?;
                let path = get("HOMEPATH").filter(|value| !value.is_empty())?;
                let mut combined = drive;
                combined.push(path);
                Some(PathBuf::from(combined))
            })
    } else {
        non_empty_env(&get, "HOME")
    }
}

fn resolve_data_dir(
    os: &str,
    name: &str,
    get: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    match os {
        "macos" => resolve_home_dir(os, &get)
            .map(|home| home.join("Library/Application Support").join(name)),
        "windows" => non_empty_env(&get, "LOCALAPPDATA")
            .or_else(|| non_empty_env(&get, "APPDATA"))
            .or_else(|| resolve_home_dir(os, &get).map(|home| home.join("AppData").join("Local")))
            .map(|base| base.join(name)),
        _ => {
            let home = resolve_home_dir(os, &get)?;
            let library = home.join("Library/Application Support").join(name);
            let shared = non_empty_env(&get, "XDG_DATA_HOME");
            Some(shared_dir(&home, shared.as_deref(), library, name))
        },
    }
}

fn resolve_config_dir(os: &str, get: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    match os {
        "windows" => non_empty_env(&get, "XDG_CONFIG_HOME")
            .filter(|path| path.is_absolute())
            .or_else(|| non_empty_env(&get, "APPDATA"))
            .or_else(|| {
                resolve_home_dir(os, &get).map(|home| home.join("AppData").join("Roaming"))
            }),
        _ => non_empty_env(&get, "XDG_CONFIG_HOME")
            .filter(|path| path.is_absolute())
            .or_else(|| resolve_home_dir(os, &get).map(|home| home.join(".config"))),
    }
}

/// The current user's home directory, using `USERPROFILE`/`HOMEDRIVE`+`HOMEPATH`
/// on Windows and `HOME` elsewhere.
pub fn home_dir() -> Option<PathBuf> {
    resolve_home_dir(std::env::consts::OS, |key| std::env::var_os(key))
}

/// The default folder of the archive `name`: in `~/Library/Application
/// Support` on macOS, `%LOCALAPPDATA%` on Windows, else in `$XDG_DATA_HOME`
/// (`~/.local/share`).
pub fn data_dir(name: &str) -> io::Result<PathBuf> {
    resolve_data_dir(std::env::consts::OS, name, |key| std::env::var_os(key)).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "User data directory is unset; set MOONMAIL_DATA_DIR",
        )
    })
}

/// The default user configuration directory: `$XDG_CONFIG_HOME` when absolute,
/// else `%APPDATA%` on Windows or `~/.config` elsewhere.
pub fn config_dir() -> PathBuf {
    resolve_config_dir(std::env::consts::OS, |key| std::env::var_os(key))
        .unwrap_or_else(|| PathBuf::from(".config"))
}

/// Earlier Linux builds used macOS's folder: an archive already there stays
/// in use rather than seeming lost.
fn shared_dir(home: &Path, shared: Option<&Path>, library: PathBuf, name: &str) -> PathBuf {
    let dir = shared
        // The XDG specification says to ignore relative paths.
        .filter(|path| path.is_absolute())
        .map_or_else(|| home.join(".local/share"), Path::to_owned)
        .join(name);
    if !dir.exists() && library.is_dir() {
        library
    } else {
        dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let pairs: Vec<(String, OsString)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OsString::from(v)))
            .collect();
        move |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[test]
    fn linux_uses_the_xdg_folder_unless_an_older_archive_exists() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let home = home.path();
        let library = home.join("Library/Application Support/moonmail");
        let dir = |shared: Option<&str>| {
            shared_dir(home, shared.map(Path::new), library.clone(), "moonmail")
        };
        let default = home.join(".local/share/moonmail");
        assert_eq!(dir(None), default);
        assert_eq!(dir(Some("relative")), default);
        // An absolute path has a drive on Windows, where this also runs.
        let data = home.join("data");
        assert_eq!(dir(data.to_str()), data.join("moonmail"));
        std::fs::create_dir_all(&library)?;
        assert_eq!(dir(None), library);
        std::fs::create_dir_all(&default)?;
        assert_eq!(dir(None), default);
        Ok(())
    }

    #[test]
    fn directories_follow_macos_linux_and_windows_conventions() {
        assert_eq!(
            resolve_data_dir("macos", "moonmail", env(&[("HOME", "/Users/alice")])),
            Some(PathBuf::from(
                "/Users/alice/Library/Application Support/moonmail"
            ))
        );
        assert_eq!(
            resolve_config_dir("macos", env(&[("HOME", "/Users/alice")])),
            Some(PathBuf::from("/Users/alice/.config"))
        );
        assert_eq!(
            resolve_data_dir(
                "windows",
                "moonmail",
                env(&[
                    ("LOCALAPPDATA", r"C:\Users\alice\AppData\Local"),
                    ("APPDATA", r"C:\Users\alice\AppData\Roaming"),
                ])
            ),
            Some(PathBuf::from(r"C:\Users\alice\AppData\Local").join("moonmail"))
        );
        assert_eq!(
            resolve_data_dir(
                "windows",
                "moonmail",
                env(&[("USERPROFILE", r"C:\Users\alice")])
            ),
            Some(
                PathBuf::from(r"C:\Users\alice")
                    .join("AppData")
                    .join("Local")
                    .join("moonmail")
            )
        );
        assert_eq!(
            resolve_config_dir(
                "windows",
                env(&[("APPDATA", r"C:\Users\alice\AppData\Roaming")])
            ),
            Some(PathBuf::from(r"C:\Users\alice\AppData\Roaming"))
        );
        assert_eq!(
            resolve_home_dir(
                "windows",
                env(&[("HOMEDRIVE", "C:"), ("HOMEPATH", r"\Users\alice")])
            ),
            Some(PathBuf::from(r"C:\Users\alice"))
        );
    }
}
