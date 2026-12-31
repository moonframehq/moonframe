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
//! With `{ save = { gpg = email, scope, acknowledge? } }` the user creates a
//! signing key for agents. Linux requires explicit acknowledgement of its
//! unlocked keyring. The variable holds the public fingerprint. A fresh
//! chat with `gpg_key` can submit a commit. Settings can request a native
//! dialog with `review_commit` or `export_revocation`. Only the host sees
//! the commit bytes, certificate and one-shot approval callback. Key
//! creation, changes and deletion also require that callback; the user's own
//! Cancel answers `{ cancelled = true }`, and a dialog that closed without an
//! answer `{ error }`. The key and
//! its settings are separate from the variables document for older clients.
//!
//! The other tool, `ssh_key` ([`agents`]), makes agents an SSH key
//! ([`ssh`]), kept as the variable that names its public half's file. The
//! private half never leaves the keyring but to sign a chat's logins, in the
//! app. `save` changes that
//! one's name, `hosts` or scope, and deleting it deletes the key. A host an
//! agent notes is `waiting` until `{ host = { id, name, keep } }` confirms or
//! dismisses it. `{ make_ssh = true, request }` makes that key before an agent
//! asks for one, answered as a `save` is.
//!
//! `app.env = { vars = { { id, name, secret, shown, scope, refused?,
//! gpg? = { public, fingerprint, email, within? }, ssh? = { public, hosts, waiting, within?, path } } },
//! pending_commit?, commit_signing?, unsaved?, unread?, in_file?, open_keyring? }`: `open_keyring` where any
//! program of the user's can read the keyring, as on Linux; `in_file` where the build has no keyring,
//! as a macOS development build: the secrets are in a private file, and no agent
//! key is made.

// keep-sorted start
#[cfg(feature = "provider")]
mod agents;
mod chats;
#[cfg(feature = "provider")]
mod gpg;
#[cfg(feature = "provider")]
#[cfg_attr(not(unix), allow(dead_code))]
mod key;
#[cfg(feature = "provider")]
mod merge;
#[cfg(feature = "provider")]
mod provider;
#[cfg(feature = "provider")]
mod signer;
#[cfg_attr(not(feature = "provider"), allow(dead_code))]
mod ssh;
// Without the provider, a launch only picks among what one shared: reading,
// writing and checking a record is the provider's.
#[cfg_attr(not(feature = "provider"), allow(dead_code))]
mod var;
#[cfg(feature = "provider")]
#[cfg_attr(not(unix), allow(dead_code))]
mod wire;
// keep-sorted end

#[cfg(feature = "provider")]
pub use {
    agents::{serve, server},
    gpg::git_signer,
    provider::{Answer, Body, Field, Question, SigningPrompt, native, native_with_signing},
};
pub use {
    chats::{Chat, offer_chats, signing_birth},
    ssh::SshKey,
    var::{GpgKey, Scope, Var},
};

use {
    secrecy::ExposeSecret as _,
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
        sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError},
        time::Duration,
    },
};

/// The server for agent keys ([`agents`]).
pub const SERVER: &str = "moonframe-ssh";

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
        // A host noted for a key, say, changes no program's environment: a
        // chat started ahead is still good.
        let same = self.generation > 0
            && self.vars.len() == vars.len()
            && self.vars.iter().zip(vars).all(|(had, has)| had.gives(has));
        self.vars = vars.into();
        self.owner = owner;
        if !same {
            self.generation += 1;
        }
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
    let cwd = cwd.and_then(real);
    given_to(&read_vars(), cwd.as_deref(), agent, |vars| {
        vars.iter().map(|var| pair(var)).collect()
    })
}

/// What `agent`, in a new chat in `cwd`, is told of the keys made for
/// agents, or of how to get one; nothing of one the user gave only to others.
/// `tool` says the chat may have been given [`SERVER`], without which it is
/// told of no key. Waits as [`for_launch`] does.
pub fn words(cwd: &Path, agent: &str, tool: bool) -> Option<String> {
    let cwd = real(cwd);
    words_of(&read_vars(), cwd.as_deref(), agent, tool && agents_ask())
}

fn words_of(vars: &[Var], cwd: Option<&Path>, agent: &str, asks: bool) -> Option<String> {
    if !asks {
        return None;
    }
    let (told, signs) = given_to(vars, cwd, Some(agent), |vars| {
        (
            ssh::words(&ssh::keys(vars)),
            vars.iter().any(|var| var.gpg.is_some()),
        )
    });
    let made = vars.iter().any(|var| var.ssh.is_some());
    let ssh = told.or_else(|| (!made).then(|| ssh::NONE_YET.to_owned()));
    if !signs {
        return ssh;
    }
    let git = "# Git commits\nWhen asked to commit, call `gpg_key` (moonframe-ssh) for each commit. Tell the user to review the pending commit in Settings, Security while Git waits. If signing fails, stop and tell the user. Do not disable signing or use personal keys.";
    Some(ssh.map_or_else(|| git.to_owned(), |ssh| format!("{ssh}\n\n{git}")))
}

/// Whether agents can ask for keys now ([`agents`]).
fn agents_ask() -> bool {
    #[cfg(feature = "provider")]
    return agents::listening();
    #[cfg(not(feature = "provider"))]
    false
}

/// The variables as they are now, once the provider read them.
fn read_vars() -> Arc<[Var]> {
    let (mut shared, waited) = READ
        .wait_timeout_while(shared(), FIRST_READ, |shared| shared.pending)
        .unwrap_or_else(PoisonError::into_inner);
    // A provider that never reads them holds up one launch, not each.
    if waited.timed_out() {
        shared.pending = false;
    }
    Arc::clone(&shared.vars)
}

/// Where `path` leads now; none when nowhere, so it gets no folder's variables.
fn real(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

/// `read` of those of `vars` that `agent` gets in `cwd`, a [`real`] folder.
/// Resolves the variables' folders on disk, but never a key's.
fn given_to<T: Default>(
    vars: &[Var],
    cwd: Option<&Path>,
    agent: Option<&str>,
    read: impl FnOnce(&[&Var]) -> T,
) -> T {
    if vars.is_empty() {
        return T::default();
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    read(&closest(vars, cwd, agent, home.as_deref(), &real))
}

fn pair(var: &Var) -> (String, String) {
    (var.name.clone(), var.value.expose_secret().to_owned())
}

fn closest<'a>(
    vars: &'a [Var],
    cwd: Option<&Path>,
    agent: Option<&str>,
    home: Option<&Path>,
    resolve: &dyn Fn(&Path) -> Option<PathBuf>,
) -> Vec<&'a Var> {
    let mut best: BTreeMap<&str, (usize, &Var)> = BTreeMap::new();
    for var in vars {
        // Kept before its name was refused: still on the page, to delete.
        if var::check_name(&var.name).is_err() {
            continue;
        }
        let fit = if var.is_key() {
            var.key_fit(cwd, agent)
        } else {
            var.scope.fit(cwd, agent, home, resolve)
        };
        let Some(fit) = fit else {
            continue;
        };
        let closer = best
            .get(var.name.as_str())
            .is_none_or(|(had, _)| fit >= *had);
        if closer {
            best.insert(&var.name, (fit, var));
        }
    }
    best.into_values().map(|(_, var)| var).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests;
