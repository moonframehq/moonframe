//! **Check for Updates…** in the app menu: asks GitHub for the newest
//! release of the app's repository (`owner/repo`), compares it with the
//! running version, and offers it. Installed apps on macOS (`.dmg` / `.zip`),
//! Windows (installer `.exe` / `.zip`) and Linux (`.tar.gz`) verify the
//! download against `SHA256SUMS` (plus the app's signature on macOS and
//! Windows), replace the running install and relaunch; runs from source open
//! the release's page to download from.
//!
//! The repository is the one a library app names with
//! `moonframe::Moonframe::updates` (the starter's is
//! `moonframehq/moonframe`), or in a profile its manifest's `updates`, with its
//! `version`, or Moonframe's `apps-v<version>` release for shipped example apps
//! (`[release]`). Releases follow GitHub's usual path: a tag `v1.2.3` (the `v`
//! is optional), published (not a draft or pre-release), with the builds as
//! assets named for their platform, such as
//! `App-1.2.3-universal-apple-darwin.dmg`, and optionally a `SHA256SUMS`
//! file the download is checked against. With **Beta Releases** on, the
//! newest pre-release counts too.
//!
//! The `updates` feature enables networking and installation. Source metadata
//! and repository validation stay available to manifests in every build.

// keep-sorted start
#[cfg(feature = "updates")]
mod beta;
#[cfg(feature = "updates")]
mod install;
#[cfg(feature = "updates")]
mod later;
#[cfg(feature = "updates")]
mod notes;
#[cfg(feature = "updates")]
mod release;
#[cfg(feature = "updates")]
mod schedule;
#[cfg(feature = "updates")]
mod seen;
// keep-sorted end

#[cfg(feature = "updates")]
pub(crate) use release::text;
#[cfg(feature = "updates")]
pub use {
    beta::{beta, load as load_beta, set_beta},
    install::{relaunch, stage},
    later::{keep_later, later, load as load_later, put_off},
    release::{Found, Release, check},
    schedule::{EVERY, Reach, checked, reach, wait},
    seen::{keep_seen, load as load_seen, news_since, seen},
};

#[cfg(feature = "updates")]
use std::{
    fs,
    time::{Duration, SystemTime},
};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// An on-disk installation that self-update can replace in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A macOS `.app` bundle (`Contents/MacOS/<exe>`).
    MacApp(PathBuf),
    /// A Linux prefix install (`<prefix>/bin/<bin>` and `<prefix>/share/<bin>`).
    LinuxPrefix { prefix: PathBuf, bin: String },
    /// A Linux flat release folder (`<root>/<exe>` beside `app/` or standalone).
    LinuxFlat { root: PathBuf, exe: String },
    /// A Windows install folder (`<root>/<exe>`).
    WindowsDir { root: PathBuf, exe: String },
}

/// Where this run's updates come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The GitHub repository, `owner/repo`.
    pub(crate) repo: String,
    /// The version running now.
    pub version: String,
    /// What the tags of its releases may start with: `"apps-v"` and
    /// `"simple-v"` for Simple, which Moonframe releases with its other apps
    /// and on its own. Empty matches standard `v<version>` tags via `/latest`.
    pub(crate) tag_prefixes: Vec<String>,
    /// Optional asset filename prefix (such as `"Commonplace-"`), used when
    /// several apps share a release.
    pub(crate) asset_prefix: Option<String>,
    /// The installation this run can replace in place, when running from an
    /// installed copy of the app being updated.
    pub(crate) target: Option<Target>,
}

impl Source {
    /// The GitHub repository, `owner/repo`.
    pub fn repo(&self) -> &str {
        &self.repo
    }

    /// What the tag of a release may start with, before its version: empty
    /// where the tag may be the version alone.
    pub fn tags(&self) -> Vec<&str> {
        if self.tag_prefixes.is_empty() {
            return vec!["v", ""];
        }
        self.tag_prefixes.iter().map(String::as_str).collect()
    }
}

/// This run's source of updates, set once at launch.
pub static SOURCE: OnceLock<Option<Source>> = OnceLock::new();

/// Where this run's updates come from, if anywhere: the menu shows Check
/// for Updates only then.
pub fn source() -> Option<&'static Source> {
    SOURCE.get().and_then(Option::as_ref)
}

/// Whether `repo` names a GitHub repository: `owner/repo`, of letters,
/// digits, `-`, `_` and `.`.
pub fn valid_repo(repo: &str) -> bool {
    let part = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    matches!(repo.split_once('/'), Some((owner, name)) if part(owner) && part(name))
}

/// The on-disk installation the running executable belongs to, if replaceable.
pub(crate) fn running_target() -> Option<Target> {
    let exe = std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .ok()?;
    let hosted_release = crate::identity().hosted && !cfg!(debug_assertions);
    running_target_from(&exe, std::env::consts::OS, hosted_release)
}

fn in_cargo_target(dir: &Path) -> bool {
    let is_profile = |name: &std::ffi::OsStr| name == "debug" || name == "release";
    let Some(name) = dir.file_name() else {
        return false;
    };
    if !is_profile(name) {
        return false;
    }
    let Some(parent) = dir.parent() else {
        return false;
    };
    parent.file_name().is_some_and(|name| name == "target")
        || parent
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == "target")
}

fn running_target_from(exe: &Path, os: &str, hosted_release: bool) -> Option<Target> {
    match os {
        "macos" => {
            let macos = exe.parent()?;
            let contents = macos.parent()?;
            let bundle = contents.parent()?;
            (macos.file_name()? == "MacOS"
                && contents.file_name()? == "Contents"
                && bundle.extension()? == "app")
                .then(|| Target::MacApp(bundle.to_owned()))
        },
        "linux" => {
            let dir = exe.parent()?;
            if in_cargo_target(dir) {
                return None;
            }
            let bin = exe.file_name()?.to_str()?.to_owned();
            if dir.file_name().is_some_and(|name| name == "bin")
                && let Some(prefix) = dir.parent()
                && (prefix.join("share").join(&bin).is_dir() || hosted_release)
            {
                return Some(Target::LinuxPrefix {
                    prefix: prefix.to_owned(),
                    bin,
                });
            }
            if dir.join("app").is_dir()
                || (hosted_release
                    && !matches!(dir.to_str(), Some("/bin" | "/usr/bin" | "/usr/local/bin")))
            {
                return Some(Target::LinuxFlat {
                    root: dir.to_owned(),
                    exe: bin,
                });
            }
            None
        },
        "windows" => {
            let dir = exe.parent()?;
            if in_cargo_target(dir) {
                return None;
            }
            let exe_name = exe.file_name()?.to_str()?.to_owned();
            if dir.join("app").is_dir() || hosted_release {
                return Some(Target::WindowsDir {
                    root: dir.to_owned(),
                    exe: exe_name,
                });
            }
            None
        },
        _ => None,
    }
}

/// The file `name` in the state folder, one per app and profile.
#[cfg(feature = "updates")]
fn state_file(name: &str, profile: Option<&str>) -> PathBuf {
    crate::paths::state(profile).with_file_name(match profile {
        Some(profile) => format!("{name}-{profile}"),
        None => name.to_owned(),
    })
}

/// Writes `text` to a state file; a failure only goes to the log.
#[cfg(feature = "updates")]
fn keep(file: &Path, text: &str) {
    let written = file
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(file, text));
    if let Err(error) = written {
        tracing::warn!("cannot write {}: {error}", file.display());
    }
}

/// How often an app left open looks whether [`plugins_due`].
#[cfg(feature = "updates")]
pub const POLL: Duration = Duration::from_secs(60 * 60);

/// Whether to look at the reviewed list for newer plugins: a day after the
/// last time that reached it.
#[cfg(feature = "updates")]
pub fn plugins_due(profile: Option<&str>) -> bool {
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    !fs::metadata(state_file(PLUGINS, profile))
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age < DAY)
}

/// Notes that the reviewed list was reached, so the next look is a day away.
#[cfg(feature = "updates")]
pub fn plugins_checked(profile: Option<&str>) {
    keep(&state_file(PLUGINS, profile), "");
}

#[cfg(feature = "updates")]
const PLUGINS: &str = "plugins-checked";

/// Whether this run checks by itself: an installed app (a bundle, or a
/// Linux prefix), or an app on the library built for release. A run from
/// source checks only when asked, and Developer Mode changes neither.
pub fn checks_by_itself() -> bool {
    cfg!(feature = "updates")
        && (crate::paths::in_bundle() || (crate::identity().hosted && !cfg!(debug_assertions)))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn repositories() {
        assert!(valid_repo("moonframehq/moonframe"));
        assert!(valid_repo("my-org/my.app_2"));
        assert!(!valid_repo("penso"));
        assert!(!valid_repo("moonframehq/moonframe/extra"));
        assert!(!valid_repo("../x"));
        assert!(!valid_repo("https://github.com/moonframehq/moonframe"));
    }

    #[test]
    fn a_tag_without_a_prefix_may_leave_the_v_out() {
        let source = |prefixes: &[&str]| Source {
            repo: "o/r".to_owned(),
            version: "1.2.3".to_owned(),
            tag_prefixes: prefixes.iter().map(|&prefix| prefix.to_owned()).collect(),
            asset_prefix: None,
            target: None,
        };
        assert_eq!(source(&[]).tags(), ["v", ""]);
        let shared = source(&["apps-v", "simple-v"]);
        assert_eq!(shared.tags(), ["apps-v", "simple-v"]);
    }

    #[test]
    fn target_detection_across_platforms() {
        let dir = tempfile::tempdir().expect("tempdir");

        // macOS .app bundle
        let mac_exe = dir.path().join("Moonmail.app/Contents/MacOS/moonmail");
        assert_eq!(
            running_target_from(&mac_exe, "macos", false),
            Some(Target::MacApp(dir.path().join("Moonmail.app")))
        );

        // Linux prefix install
        let prefix = dir.path().join("prefix");
        #[cfg(not(feature = "updates"))]
        use std::fs;
        fs::create_dir_all(prefix.join("bin")).expect("bin");
        fs::create_dir_all(prefix.join("share/moonframe-folio")).expect("share");
        let linux_prefix_exe = prefix.join("bin/moonframe-folio");
        assert_eq!(
            running_target_from(&linux_prefix_exe, "linux", false),
            Some(Target::LinuxPrefix {
                prefix: prefix.clone(),
                bin: "moonframe-folio".to_owned(),
            })
        );

        // Linux flat release folder
        let flat = dir.path().join("Moonframe-1.10.0-x86_64-unknown-linux-gnu");
        fs::create_dir_all(flat.join("app")).expect("app");
        let linux_flat_exe = flat.join("moonframe");
        assert_eq!(
            running_target_from(&linux_flat_exe, "linux", false),
            Some(Target::LinuxFlat {
                root: flat.clone(),
                exe: "moonframe".to_owned(),
            })
        );

        // Cargo build folders are never self-updated
        let cargo_exe = dir.path().join("target/release/moonmail");
        assert_eq!(running_target_from(&cargo_exe, "linux", true), None);
        assert_eq!(running_target_from(&cargo_exe, "windows", true), None);

        // Windows installed folder
        let win_dir = dir.path().join("Programs/Moonmail");
        fs::create_dir_all(&win_dir).expect("win_dir");
        let win_exe = win_dir.join("moonmail.exe");
        assert_eq!(
            running_target_from(&win_exe, "windows", true),
            Some(Target::WindowsDir {
                root: win_dir,
                exe: "moonmail.exe".to_owned(),
            })
        );
    }
}
