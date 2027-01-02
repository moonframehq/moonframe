//! What a plugin needs of the app it runs in: the oldest Moonframe, the
//! oldest version of an app such as Simple, and permissions this one knows.
//!
//! ```toml
//! [plugin]
//! moonframe = "1.12.0"
//! needs     = { simple = "1.11.207" }
//! ```
//!
//! An app has a version of its own, as it can be released on an older
//! Moonframe than the one its files were written beside.

use {
    super::{permissions, printable},
    crate::paths::Folders,
    std::{collections::BTreeMap, sync::OnceLock},
};

/// How the user gets an app that does more. Its files can be newer than the
/// program that runs them, so it may be the newest there is.
const RENEW: &str =
    "Update the app once a newer version is out, or restart it if it was just updated.";

/// The oldest version of each app, by the `name` in its `moonframe.toml`.
pub(super) type Apps = BTreeMap<String, String>;

/// The app this process runs.
struct Running {
    name: String,
    title: String,
    version: String,
}

static RUNNING: OnceLock<Running> = OnceLock::new();

/// Notes that the app of `folders` is the one that runs. Until then, no
/// plugin is told to need a newer one.
pub fn runs(folders: &Folders) {
    let identity = crate::identity();
    // Only Moonframe's own version says that it is built from source: an
    // app's `1.2.0`, or a host's, is a release as any other.
    let version = match folders.manifest().and_then(|app| app.version) {
        Some(version) => version,
        None if identity.hosted => identity.version.clone(),
        None => built(&identity.version),
    };
    let _ = RUNNING.set(Running {
        name: folders.app_name(),
        title: folders.title(),
        version,
    });
}

/// Moonframe's `version`, as it is compared. The last number is a release's
/// (`scripts/release/stamp-version.py`): 0 is a build from source, taken for
/// the newest of its line.
fn built(version: &str) -> String {
    match version.strip_suffix(".0") {
        Some(line) if line.contains('.') => format!("{line}.{}", u64::MAX),
        _ => version.to_owned(),
    }
}

/// The numbers of a version, however many: an app's can have more than a
/// plugin's three. Each as its length and digits, which order as numbers of any
/// size do, without the zeros at the end. None when it is no version.
fn numbers(version: &str) -> Option<Vec<(usize, &str)>> {
    let mut parts = Vec::new();
    for part in version.split('.') {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let digits = part.trim_start_matches('0');
        parts.push((digits.len(), digits));
    }
    while parts.last().is_some_and(|(length, _)| *length == 0) {
        parts.pop();
    }
    Some(parts)
}

/// Whether `running` is older than `needs`: also when it can't be told, so
/// that no version goes around what a plugin needs.
fn older(running: &str, needs: &str) -> bool {
    // What is no version is refused where the manifest is read.
    let Some(needs) = numbers(needs) else {
        return false;
    };
    // A pre-release runs what its release does.
    let core = running.split(['-', '+']).next().unwrap_or(running);
    numbers(core).is_none_or(|running| running < needs)
}

/// What a plugin needs that this app is too old for, such as `Simple 1.12.0`.
pub(super) fn unmet(moonframe: Option<&str>, apps: &Apps) -> Option<String> {
    unmet_by(RUNNING.get(), moonframe, apps)
}

fn unmet_by(app: Option<&Running>, moonframe: Option<&str>, apps: &Apps) -> Option<String> {
    let here = built(env!("CARGO_PKG_VERSION"));
    if let Some(needs) = moonframe.filter(|needs| older(&here, needs)) {
        return Some(format!("Moonframe {}", printable(needs)));
    }
    let app = app?;
    let needs = apps.get(&app.name)?;
    older(&app.version, needs).then(|| format!("{} {}", app.title, printable(needs)))
}

/// [`unmet`], or that one of its `permissions` is a later Moonframe's.
pub(super) fn all_unmet(
    moonframe: Option<&str>,
    apps: &Apps,
    permissions: &[String],
) -> Option<String> {
    unmet(moonframe, apps)
        .or_else(|| permissions::unknown(permissions).map(|_| "a newer Moonframe".to_owned()))
}

/// That it needs `what`, for the user, with what to do about it.
pub(super) fn told(what: &str) -> String {
    format!("Needs {what}. {RENEW}")
}

/// That a plugin asks for `permission`, which no permission here is.
pub(super) fn unknown(permission: &str) -> String {
    format!(
        "it needs a newer Moonframe, or another app: this one does not know its permission `{}`. \
         {RENEW}",
        printable(permission)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_from_source_is_the_newest_of_its_line() {
        let source = built("1.11.0");
        assert!(!older(&source, "1.11.207") && older(&source, "1.12"));
        assert_eq!(built("1.11.206"), "1.11.206");
        assert!(older("1.11.206", "1.11.207") && !older("1.11.206", "1.11.206"));
        // An app's own version says what it is.
        assert!(older("1.2.0", "1.2.5") && !older("1.2.0", "1.2"));
        assert!(!older("1.12.0-beta.1", "1.12.0"));
        assert!(older("1.0", "2") && !older("2.0", "2"));
        // An app's can have more numbers, or be none a plugin can count on.
        assert!(older("1.2.3.4", "2.0.0") && !older("1.2.3.4", "1.2.3"));
        assert!(older("1.9", "1.10") && !older("1.2.3+build.5", "1.2.3"));
        assert!(older("dev", "1.0"));
    }

    #[test]
    fn a_plugin_needs_a_version_of_the_app_that_runs() {
        let simple = Running {
            name: "simple".to_owned(),
            title: "Simple".to_owned(),
            version: "1.11.206".to_owned(),
        };
        let needs = |name: &str, version: &str| {
            let apps = Apps::from([(name.to_owned(), version.to_owned())]);
            unmet_by(Some(&simple), None, &apps)
        };
        assert_eq!(
            needs("simple", "1.11.207").as_deref(),
            Some("Simple 1.11.207")
        );
        assert_eq!(needs("simple", "1.11.206"), None);
        // Another app's says nothing of this one.
        assert_eq!(needs("moonmail", "9.0"), None);
        let moonframe = unmet_by(Some(&simple), Some("999.0"), &Apps::new());
        assert_eq!(moonframe.as_deref(), Some("Moonframe 999.0"));
    }
}
