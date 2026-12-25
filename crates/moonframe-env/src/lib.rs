//! Environment variables and secrets the user keeps for what the app starts:
//! the terminals it opens and the agents its chats run. Set on the Settings
//! page through the `env` native provider (the `provider` feature), kept in
//! that provider's `secrets` (the Keychain in a signed macOS app), and added
//! to a program's environment as it starts, by [`for_launch`].
//!
//! Unlike an account, whose token the app keeps and uses itself, a variable
//! is **handed over**: the program and everything it runs can read it. So
//! each one says where it goes ([`Scope`]): everywhere, to what starts in a
//! folder, or to some agents only; a closer one wins over a wider one of the
//! same name. Names the app or the system sets (`PATH`, `HOME`, `HC_*`,
//! `LD_*`, `DYLD_*`, ...) are refused, so a variable can't take over how a
//! program is found or loaded.
//!
//! No mod reads a secret's value: `app.env` shows its last characters at
//! most. Only the page's mods (`[settings] env` in provider.toml) change
//! them.
//!
//! A program has what was kept when it started: a change reaches the next
//! one. A chat started ahead of its first prompt is started again when they
//! changed since ([`generation`]).
//!
//! From the mods in `[settings] env`:
//! - `{ save = { id?, name, value?, secret, scope = { kind, folder?, agents? } } }`:
//!   adds one, or changes the one `id` names (without `value`, its value
//!   stays). Answered `{ saved = id }` or `{ error }`.
//! - `{ delete = id }`.
//! - `{ import = "<.env text>", scope? }`: each `NAME=value` line, as a
//!   secret, given everywhere unless `scope` says otherwise; one of a name
//!   already given there is replaced. Answered `{ imported = count, errors }`.
//! - `{ retry = true }`: saves again what `unsaved` says was not.
//!
//! `app.env = { vars = { { id, name, secret, shown, scope } }, unsaved?,
//! unread? }`.

// keep-sorted start
#[cfg(feature = "provider")]
mod provider;
mod var;
// keep-sorted end

#[cfg(feature = "provider")]
pub use provider::native;
pub use var::{Scope, Var};

use {
    secrecy::ExposeSecret as _,
    std::{
        collections::BTreeMap,
        path::Path,
        sync::{Arc, LazyLock, PoisonError, RwLock},
    },
};

/// What the provider last loaded or saved, for the launches of this run.
struct Shared {
    vars: Arc<[Var]>,
    generation: u64,
}

static SHARED: LazyLock<RwLock<Shared>> = LazyLock::new(|| {
    RwLock::new(Shared {
        vars: Arc::from(Vec::new()),
        generation: 0,
    })
});

/// Takes `vars` for every launch from now on.
pub(crate) fn share(vars: &[Var]) {
    let mut shared = SHARED.write().unwrap_or_else(PoisonError::into_inner);
    shared.vars = vars.into();
    shared.generation += 1;
}

/// Counts the changes to the variables in this run: a program started at
/// another count may have others.
pub fn generation() -> u64 {
    SHARED
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .generation
}

/// The variables a program starting in `cwd` gets, as `agent` (`None` for
/// a terminal's shell): for each name, the closest of those that fit.
/// Cheap, and never waits on the keyring: the provider read that already.
pub fn for_launch(cwd: Option<&Path>, agent: Option<&str>) -> Vec<(String, String)> {
    let vars = Arc::clone(&SHARED.read().unwrap_or_else(PoisonError::into_inner).vars);
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    pick(&vars, cwd, agent, home.as_deref())
}

fn pick(
    vars: &[Var],
    cwd: Option<&Path>,
    agent: Option<&str>,
    home: Option<&Path>,
) -> Vec<(String, String)> {
    let mut best: BTreeMap<&str, (usize, &Var)> = BTreeMap::new();
    for var in vars {
        let Some(fit) = var.scope.fit(cwd, agent, home) else {
            continue;
        };
        let closer = best
            .get(var.name.as_str())
            .is_none_or(|(had, _)| fit >= *had);
        if closer {
            best.insert(&var.name, (fit, var));
        }
    }
    best.into_iter()
        .map(|(name, (_, var))| (name.to_owned(), var.value.expose_secret().to_owned()))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests;
