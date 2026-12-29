//! **Beta Releases** in the app menu: whether updates include GitHub's
//! pre-releases. The choice is kept per app and profile, in the state
//! folder, beside the automatic check's stamps.

use std::{
    fs,
    path::PathBuf,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

/// Whether this run is offered pre-releases; see [`load`].
static ON: AtomicBool = AtomicBool::new(false);

/// Where the choice is kept, set by [`load`].
static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Reads `profile`'s choice at launch: off unless the user turned it on.
pub fn load(profile: Option<&str>) {
    let file = super::state_file("update-beta", profile);
    let on = fs::read_to_string(&file).is_ok_and(|text| text.trim() == "on");
    ON.store(on, Ordering::Relaxed);
    let _ = FILE.set(file);
}

/// Whether updates include pre-releases.
pub fn beta() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Turns pre-releases on or off, for this run and the next ones.
pub fn set_beta(on: bool) {
    ON.store(on, Ordering::Relaxed);
    let Some(file) = FILE.get() else {
        return;
    };
    let text = if on {
        "on\n"
    } else {
        "off\n"
    };
    super::keep(file, text);
}
