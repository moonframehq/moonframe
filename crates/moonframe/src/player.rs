//! Running one exported window as an app of its own: what the player of a
//! Mac app exported from Simple (`crates/moonframe-player`) is built on.
//!
//! It differs from [`Moonframe::run`](crate::Moonframe::run) where a person's
//! records are at stake. Everything read from the disk is read on a worker,
//! and a problem there shows in a window that names the app rather than
//! falling back to another one. The instance lock is strict (`instance`),
//! a second launch is heard as it happens (`activation`), and an edit that
//! could not be saved stops further ones (`saving`). It runs as
//! `--no-user` does, so nothing of Moonframe's own (the inbox looked at a few
//! times a second, the history, Tailor's log) starts, and with no provider,
//! map tile or second main window.

// keep-sorted start
mod activation;
mod instance;
mod open;
mod problem;
mod saving;
// keep-sorted end

pub(crate) use saving::{closes, on};
use {
    crate::{launch::Moonframe, paths},
    moonframe_core::{Roots, entries::Entries},
    std::{
        path::PathBuf,
        process::ExitCode,
        sync::atomic::{AtomicBool, Ordering},
    },
};
pub use {
    instance::Place,
    open::{Opening, Started},
    problem::Problem,
};
#[cfg(all(test, unix, feature = "markdown"))]
pub(crate) use {open::unloaded, problem::show as show_problem, saving::watch};

/// Set for good as a player starts, before anything draws.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Whether this process is an exported app. It asks nothing of the network,
/// not even the map tiles any other received window may have, and its files
/// never change.
pub(crate) fn running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

pub(crate) fn set_running() {
    RUNNING.store(true, Ordering::Relaxed);
}

/// What an About says draws the app: nothing in an exported one, whose
/// recipients it means nothing to.
pub(crate) fn renderer(cx: &gpui_kit::App) -> &'static str {
    if on(cx) {
        ""
    } else {
        "GPUI"
    }
}

/// What this build lets a window draw with, for a check to read it as one.
pub fn capabilities() -> std::collections::BTreeMap<String, bool> {
    crate::capabilities::compiled()
}

/// The app's `Contents/Resources`, if the executable runs from one.
pub fn resources() -> Option<PathBuf> {
    paths::resources()
}

/// What the packaged app `profile` draws from, with the window registered in
/// `entries`. An app that brings a provider is refused: none ever runs here.
pub fn roots(entries: &Entries, profile: &str) -> Result<Roots, Problem> {
    let roots = entries.apply(open::folders(profile)?.roots());
    refuse_providers(&roots, entries)?;
    Ok(roots)
}

pub(crate) fn refuse_providers(roots: &Roots, entries: &Entries) -> Result<(), Problem> {
    let own = moonframe_providers::names(roots).into_iter().next();
    let sent = || {
        let entries = entries.snapshot();
        let bringing = entries.values().find(|entry| entry.provider_dir().exists());
        bringing.map(|entry| entry.name.clone())
    };
    match own.or_else(sent) {
        Some(name) => Err(Problem::new(format!(
            "It brings the provider `{name}`, and an exported app runs none. Export it again \
             without one."
        ))),
        None => Ok(()),
    }
}

impl Moonframe {
    /// Runs the one window `prepare` makes ready, as an app of its own.
    ///
    /// `prepare` runs on a worker while the system starts the app: it checks
    /// what was packaged, takes the lock ([`Opening::claim`]), opens the
    /// store and registers the window. `None` ends this launch, as the app
    /// running already was asked to come forward. With `background` the
    /// window opens behind the others.
    pub fn run_player(
        self,
        background: bool,
        prepare: impl FnOnce(&Opening) -> Result<Option<Started>, Problem> + Send + 'static,
    ) -> ExitCode {
        for error in &self.errors {
            eprintln!("{error}");
        }
        if !self.errors.is_empty() {
            return ExitCode::FAILURE;
        }
        set_running();
        open::run(self, background, prepare)
    }
}
