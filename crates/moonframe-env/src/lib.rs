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
//! `LD_*`, `DYLD_*`, most of `GIT_*`, ...) are refused, so a variable can't
//! take over how a program is found or loaded; one kept from before is given
//! to nothing. An import asks about any other name not known to only hold a
//! credential or a figure, as a tool may run what it says (`EDITOR`).
//!
//! No mod reads a secret's value: `app.env` shows its last characters at
//! most. Only the page's mods (`[settings] env` in provider.toml) change
//! them.
//!
//! A folder matches once resolved on disk (`..`, links), the launch's too.
//! A launch in the first moments of the app waits, on its own thread and
//! for a few seconds at most, for the provider's first read ([`expect`]).
//!
//! A program has what was kept when it started: a change reaches the next
//! one. A chat started ahead of its first prompt is started again when they
//! changed since ([`generation`]).
//!
//! From the mods in `[settings] env`:
//! - `{ save = { id?, name, value?, secret, scope = { kind, folder?, agents? } } }`:
//!   adds one, or changes the one `id` names (without `value`, its value
//!   stays; making a secret plain needs it again, as every mod reads a plain
//!   one). Answered `{ saved = id }` or `{ error }`.
//! - `{ delete = id }`.
//! - `{ import = "<.env text>", scope?, risky?, request? }`: each `NAME=value` line, as a
//!   secret, given everywhere unless `scope` says otherwise; one of a name
//!   already given there is replaced. Answered `{ imported = count, errors }`,
//!   or `{ asks = names }` with nothing imported when a tool may run what
//!   those say: `risky = "keep"` then imports them too, `"leave"` the rest.
//!   Every answer repeats `request`, to tell which import it is of.
//! - `{ retry = true }`: saves again what `unsaved` says was not.
//!
//! `app.env = { vars = { { id, name, secret, shown, scope, refused? } },
//! unsaved?, unread? }`.

// keep-sorted start
#[cfg(feature = "provider")]
mod provider;
// Without the provider, a launch only picks among what one shared: reading,
// writing and checking a record is the provider's.
#[cfg_attr(not(feature = "provider"), allow(dead_code))]
mod var;
// keep-sorted end

#[cfg(feature = "provider")]
pub use provider::native;
pub use var::{Scope, Var};

use {
    secrecy::ExposeSecret as _,
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
        sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError},
        time::Duration,
    },
};

/// Longest a launch waits for the variables to be read the first time.
const FIRST_READ: Duration = Duration::from_secs(3);

/// What the provider last loaded or saved, for the launches of this run.
struct Shared {
    vars: Arc<[Var]>,
    generation: u64,
    /// The provider instance that shared them, which alone may take them
    /// back.
    owner: u64,
    /// The provider is to read them and has not yet: launches wait.
    pending: bool,
}

static SHARED: LazyLock<Mutex<Shared>> = LazyLock::new(|| {
    Mutex::new(Shared {
        vars: Arc::from(Vec::new()),
        generation: 0,
        owner: 0,
        pending: false,
    })
});
static READ: Condvar = Condvar::new();

fn shared() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The app runs the `env` provider: until it has read the variables, or for
/// [`FIRST_READ`] at most, launches wait for them rather than start without.
pub fn expect() {
    let mut shared = shared();
    if shared.generation == 0 {
        shared.pending = true;
    }
}

/// Takes `vars`, shared by provider instance `owner`, for every launch from
/// now on.
#[cfg_attr(not(feature = "provider"), allow(dead_code))]
pub(crate) fn share(owner: u64, vars: &[Var]) {
    shared().share(owner, vars);
    READ.notify_all();
}

/// Provider instance `owner` stopped ([`Shared::forget`]).
#[cfg_attr(not(feature = "provider"), allow(dead_code))]
pub(crate) fn forget(owner: u64) {
    shared().forget(owner);
}

#[cfg_attr(not(feature = "provider"), allow(dead_code))]
impl Shared {
    fn share(&mut self, owner: u64, vars: &[Var]) {
        self.vars = vars.into();
        self.owner = owner;
        self.generation += 1;
        self.pending = false;
    }

    /// Launches no longer get what `owner` shared, unless another instance
    /// has shared its own since. It may be restarting: launches wait for the
    /// next instance's read as they do for the first, at most
    /// [`FIRST_READ`], so one opened in between still gets the variables;
    /// when it was removed, the first launch that waits gives up for the
    /// rest.
    fn forget(&mut self, owner: u64) {
        if self.owner != owner {
            return;
        }
        self.vars = Arc::from(Vec::new());
        self.owner = 0;
        self.generation += 1;
        self.pending = true;
    }
}

/// Counts the changes to the variables in this run: a program started at
/// another count may have others.
pub fn generation() -> u64 {
    shared().generation
}

/// The variables a program starting in `cwd` gets, as `agent` (`None` for
/// a terminal's shell): for each name, the closest of those that fit.
/// Never reads the keyring, but resolves folders on disk and may wait for
/// the provider's first read ([`expect`]): call it off the window's thread.
pub fn for_launch(cwd: Option<&Path>, agent: Option<&str>) -> Vec<(String, String)> {
    let vars = {
        let shared = shared();
        let (mut shared, waited) = READ
            .wait_timeout_while(shared, FIRST_READ, |shared| shared.pending)
            .unwrap_or_else(PoisonError::into_inner);
        // A provider that never reads them holds up one launch, not each.
        if waited.timed_out() {
            shared.pending = false;
        }
        Arc::clone(&shared.vars)
    };
    if vars.is_empty() {
        return Vec::new();
    }
    let resolve = |path: &Path| std::fs::canonicalize(path).ok();
    // A folder that can't be resolved gets no folder's variables.
    let cwd = cwd.and_then(resolve);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    pick(&vars, cwd.as_deref(), agent, home.as_deref(), &resolve)
}

fn pick(
    vars: &[Var],
    cwd: Option<&Path>,
    agent: Option<&str>,
    home: Option<&Path>,
    resolve: &dyn Fn(&Path) -> Option<PathBuf>,
) -> Vec<(String, String)> {
    let mut best: BTreeMap<&str, (usize, &Var)> = BTreeMap::new();
    for var in vars {
        // Kept before its name was refused: still on the page, to delete.
        if var::check_name(&var.name).is_err() {
            continue;
        }
        let Some(fit) = var.scope.fit(cwd, agent, home, resolve) else {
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
