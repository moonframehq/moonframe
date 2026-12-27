//! Mooncast, on Moonframe: a launcher that a shortcut shows over any app. Type
//! to open an app, look through what you copied, or press Tab to ask a small
//! agent. Its window is laid out by the Luau in `app/`; Rust adds `app.index`
//! (the apps, their ranking and the clipboard). Plugins add rows of their
//! own: see `README.md`.
//!
//! `cargo run --release -p mooncast` opens it; `-- --check` loads it
//! headlessly; edits to `app/` show live.

// keep-sorted start
mod apps;
mod clips;
mod index;
mod login;
mod rank;
mod system;
mod tools;
// keep-sorted end

use {
    moonframe::Moonframe,
    std::{path::PathBuf, process::ExitCode},
};

const NAME: &str = "mooncast";
/// What shows the launcher; `MOONCAST_KEYS` takes another. Linux desktops
/// have Alt-Space open the menu of the window in front.
const KEYS: &str = if cfg!(target_os = "linux") {
    "ctrl-space"
} else {
    "alt-space"
};

/// `~/.cache/mooncast`, where app icons are kept for views to show: the same
/// folder on every system, as Moonframe has it.
pub(crate) fn cache() -> Option<PathBuf> {
    folder("XDG_CACHE_HOME", ".cache")
}

/// `~/.local/state/mooncast`, where the index of the apps is kept.
pub(crate) fn state() -> Option<PathBuf> {
    folder("XDG_STATE_HOME", ".local/state")
}

fn folder(set: &str, usual: &str) -> Option<PathBuf> {
    let base = std::env::var_os(set)
        .filter(|base| !base.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(std::env::home_dir()?.join(usual)))?;
    Some(base.join(NAME))
}

fn main() -> ExitCode {
    let keys = std::env::var("MOONCAST_KEYS").unwrap_or_else(|_| KEYS.to_owned());
    let mut app = Moonframe::new(NAME)
        .title("Mooncast")
        .app_id("dev.moonframe.mooncast")
        .version(env!("CARGO_PKG_VERSION"))
        .app_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/app"))
        .single_instance()
        .launcher(&keys)
        .native("index", index::Index::default)
        .native("tools", tools::Tools::default);
    // Started again, it only shows or hides the one that runs: on a desktop
    // that gives apps no shortcut, that is what the user's own one does.
    if let Some(code) = app.hand_over_if_running() {
        return code;
    }
    app.run()
}
