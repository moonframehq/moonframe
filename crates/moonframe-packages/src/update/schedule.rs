//! When the app checks by itself: every hour it reads the newest page of
//! releases, one small request, and once a day all of them. GitHub answers
//! an address 60 times an hour, which every app open there shares.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// How often the app checks by itself, and how long after a check that
/// could not reach GitHub it tries again.
pub const EVERY: Duration = Duration::from_secs(60 * 60);

/// How often such a check reads every release: a version can sit on a later
/// page, behind another app's releases.
const EVERY_FULL: Duration = Duration::from_secs(24 * 60 * 60);

/// How far a check reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The newest page of releases.
    Newest,
    /// All of them.
    Full,
}

/// The files whose times say when the last checks reached GitHub, per app
/// and profile, in the state folder.
fn stamp(reach: Reach, profile: Option<&str>) -> PathBuf {
    let name = match reach {
        Reach::Newest => "update-checked",
        Reach::Full => "update-checked-all",
    };
    super::state_file(name, profile)
}

/// How long until `every` has passed since `file` was written; zero when it
/// is missing, or from the future.
fn left(file: &Path, every: Duration) -> Duration {
    fs::metadata(file)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .map_or(Duration::ZERO, |age| every.saturating_sub(age))
}

/// How long until the next automatic check; zero when it is due. Reads the
/// disk.
pub fn wait(profile: Option<&str>) -> Duration {
    left(&stamp(Reach::Newest, profile), EVERY)
}

/// How far the automatic check due now reads. Reads the disk.
pub fn reach(profile: Option<&str>) -> Reach {
    if left(&stamp(Reach::Full, profile), EVERY_FULL).is_zero() {
        Reach::Full
    } else {
        Reach::Newest
    }
}

/// Notes that a check reached GitHub, so the next waits its turn. Writes to
/// the disk.
pub fn checked(reach: Reach, profile: Option<&str>) {
    super::keep(&stamp(Reach::Newest, profile), "");
    if reach == Reach::Full {
        super::keep(&stamp(Reach::Full, profile), "");
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_check_waits_out_what_is_left_of_its_hour() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("update-checked");
        assert_eq!(left(&file, EVERY), Duration::ZERO, "never checked");

        let written = fs::File::create(&file).expect("stamp");
        let set = |time| written.set_modified(time).expect("set the time");
        let now = SystemTime::now();
        set(now - Duration::from_secs(20 * 60));
        let wait = left(&file, EVERY);
        assert!(wait <= Duration::from_secs(40 * 60), "{wait:?}");
        assert!(wait > Duration::from_secs(39 * 60), "{wait:?}");
        assert!(!left(&file, EVERY_FULL).is_zero());

        set(now - EVERY);
        assert_eq!(left(&file, EVERY), Duration::ZERO, "an hour old");
        set(now + EVERY);
        assert_eq!(left(&file, EVERY), Duration::ZERO, "the clock went back");
    }
}
