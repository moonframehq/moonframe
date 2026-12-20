//! Production diagnostics for Moonmail: PII-redacted rotating logs, redacted
//! crash reports, a 5-second hang watchdog, and bug-report bundle collection.

// keep-sorted start
pub mod bundle;
pub mod crash;
pub mod logger;
pub mod redact;
pub mod rotating;
pub mod watchdog;
// keep-sorted end

use std::path::PathBuf;

/// Runtime mode used to keep demo and read-only logs isolated from production.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    Normal,
    Demo,
    ReadOnly,
}

impl Profile {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Demo => "demo",
            Self::ReadOnly => "read-only",
        }
    }
}

/// Target platform family for portable logs-directory resolution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Platform {
    MacOs,
    Linux,
    Windows,
}

impl Platform {
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// Resolve Moonmail's portable logs directory for the current platform.
///
/// Precedence:
/// 1. `MOONMAIL_LOGS_DIR` (explicit override)
/// 2. `$MOONMAIL_DATA_DIR/logs` (when an isolated archive directory is active)
/// 3. OS-standard per-user logs directory:
///    - macOS: `~/Library/Logs/Moonmail`
///    - Linux / Unix: `$XDG_STATE_HOME/moonmail/logs` (fallback `~/.local/state/moonmail/logs`)
///    - Windows: `%LOCALAPPDATA%\Moonmail\logs` (fallback `%USERPROFILE%\AppData\Local\Moonmail\logs`)
pub fn logs_dir(profile: Profile) -> PathBuf {
    resolve_logs_dir(Platform::current(), profile, |key| {
        std::env::var_os(key).map(PathBuf::from)
    })
}

/// Pure, testable implementation of [`logs_dir`].
pub fn resolve_logs_dir(
    platform: Platform,
    profile: Profile,
    mut env: impl FnMut(&str) -> Option<PathBuf>,
) -> PathBuf {
    let non_empty = |path: Option<PathBuf>| path.filter(|p| !p.as_os_str().is_empty());

    if let Some(explicit) = non_empty(env("MOONMAIL_LOGS_DIR")) {
        return explicit;
    }
    if let Some(data_dir) = non_empty(env("MOONMAIL_DATA_DIR")) {
        return data_dir.join("logs");
    }

    let suffix_title = match profile {
        Profile::Normal => "Moonmail",
        Profile::Demo => "Moonmail-Demo",
        Profile::ReadOnly => "Moonmail-ReadOnly",
    };
    let suffix_lower = match profile {
        Profile::Normal => "moonmail",
        Profile::Demo => "moonmail-demo",
        Profile::ReadOnly => "moonmail-read-only",
    };

    match platform {
        Platform::MacOs => {
            if let Some(home) = non_empty(env("HOME")) {
                home.join("Library").join("Logs").join(suffix_title)
            } else {
                std::env::temp_dir().join(suffix_lower).join("logs")
            }
        },
        Platform::Windows => {
            if let Some(local_app_data) = non_empty(env("LOCALAPPDATA")) {
                local_app_data.join(suffix_title).join("logs")
            } else if let Some(user_profile) = non_empty(env("USERPROFILE")) {
                user_profile
                    .join("AppData")
                    .join("Local")
                    .join(suffix_title)
                    .join("logs")
            } else {
                std::env::temp_dir().join(suffix_lower).join("logs")
            }
        },
        Platform::Linux => {
            if let Some(xdg_state) = non_empty(env("XDG_STATE_HOME")) {
                xdg_state.join(suffix_lower).join("logs")
            } else if let Some(home) = non_empty(env("HOME")) {
                home.join(".local")
                    .join("state")
                    .join(suffix_lower)
                    .join("logs")
            } else {
                std::env::temp_dir().join(suffix_lower).join("logs")
            }
        },
    }
}

/// Format a UTC timestamp suitable for crash/hang filenames (`YYYYMMDD-HHMMSSZ`).
pub(crate) fn file_timestamp() -> String {
    chrono::Utc::now().format("%Y%m%d-%H%M%SZ").to_string()
}

/// Prune files matching `prefix` and `suffix` in `dir`, keeping only the newest
/// `keep` files ordered by filename (lexicographic timestamp order) and mtime.
pub(crate) fn prune_reports(dir: &std::path::Path, prefix: &str, suffix: &str, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut matching: Vec<(std::time::SystemTime, String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !(name.starts_with(prefix) && name.ends_with(suffix)) {
                return None;
            }
            let modified = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, name, entry.path()))
        })
        .collect();
    // Sort oldest first; filename breaks ties when two reports land in the same second.
    matching.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let surplus = matching.len().saturating_sub(keep);
    for (_, _, path) in matching.into_iter().take(surplus) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use {super::*, std::collections::HashMap};

    fn lookup<'a>(vars: &'a HashMap<&'a str, &'a str>) -> impl FnMut(&str) -> Option<PathBuf> + 'a {
        move |key| vars.get(key).map(PathBuf::from)
    }

    #[test]
    fn logs_dir_resolves_portably_across_platforms() {
        let mac_env = HashMap::from([("HOME", "/Users/tester")]);
        assert_eq!(
            resolve_logs_dir(Platform::MacOs, Profile::Normal, lookup(&mac_env)),
            PathBuf::from("/Users/tester/Library/Logs/Moonmail")
        );
        assert_eq!(
            resolve_logs_dir(Platform::MacOs, Profile::Demo, lookup(&mac_env)),
            PathBuf::from("/Users/tester/Library/Logs/Moonmail-Demo")
        );
        assert_eq!(
            resolve_logs_dir(Platform::MacOs, Profile::ReadOnly, lookup(&mac_env)),
            PathBuf::from("/Users/tester/Library/Logs/Moonmail-ReadOnly")
        );

        let linux_xdg = HashMap::from([
            ("HOME", "/home/tester"),
            ("XDG_STATE_HOME", "/var/state/custom"),
        ]);
        assert_eq!(
            resolve_logs_dir(Platform::Linux, Profile::Normal, lookup(&linux_xdg)),
            PathBuf::from("/var/state/custom/moonmail/logs")
        );
        let linux_default = HashMap::from([("HOME", "/home/tester")]);
        assert_eq!(
            resolve_logs_dir(Platform::Linux, Profile::Normal, lookup(&linux_default)),
            PathBuf::from("/home/tester/.local/state/moonmail/logs")
        );

        let win_local = HashMap::from([("LOCALAPPDATA", r"C:\Users\tester\AppData\Local")]);
        assert_eq!(
            resolve_logs_dir(Platform::Windows, Profile::Normal, lookup(&win_local)),
            PathBuf::from(r"C:\Users\tester\AppData\Local")
                .join("Moonmail")
                .join("logs")
        );

        let override_env = HashMap::from([
            ("HOME", "/Users/tester"),
            ("MOONMAIL_DATA_DIR", "/tmp/archive"),
            ("MOONMAIL_LOGS_DIR", "/tmp/explicit-logs"),
        ]);
        assert_eq!(
            resolve_logs_dir(Platform::MacOs, Profile::Normal, lookup(&override_env)),
            PathBuf::from("/tmp/explicit-logs")
        );

        let data_override = HashMap::from([
            ("HOME", "/Users/tester"),
            ("MOONMAIL_DATA_DIR", "/tmp/archive"),
        ]);
        assert_eq!(
            resolve_logs_dir(Platform::MacOs, Profile::Normal, lookup(&data_override)),
            PathBuf::from("/tmp/archive/logs")
        );
    }
}
