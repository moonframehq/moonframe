//! Setting up an agent from inside the app, for a user who has none: which
//! can be installed here, one install at a time, and a sign-in.
//!
//! Simple uses Sheprd's pinned install recipes. Windows uses global npm
//! packages with lifecycle scripts disabled. Only a starter can request an
//! install, and the provider stops it when the app exits.
//!
//! Messages, from `starters` alone:
//! - `{ install = "<agent>" }` installs one of `installable`;
//!   `{ cancel_install = true }` stops that, or puts away how it failed.
//! - `{ sign_in = "<agent>", method, key? }` starts a way to sign in, `key`
//!   being the API key where the method takes one; `{ sign_in_code = "..." }`
//!   gives the code its page showed; `{ cancel_sign_in = true }` ends it, or
//!   puts the offer away. With `chat` each is for the agent of that chat,
//!   which asks for it itself (`chat.sign_in`).
//!
//! `app.chat.setup` is `{ looked?, looking, installable, install?, sign_in? }`:
//! `looked` says how the last look for agents ended, `"ready"` or `"failed"`,
//! nil before the first has; `install` is `{ agent, name, step, error? }`; and
//! `sign_in`, of a chat too, is `{ agent, name, auth, methods }`, the last two as
//! the `sign-in` component takes them. A key or code is never shared, saved or
//! logged. Windows setup also supplies windows_commands, the pinned npm
//! commands to copy when the user wants to run them manually.

// keep-sorted start
mod install;
mod sign_in;
#[cfg(any(windows, test))]
mod windows;
// keep-sorted end

pub(crate) use sign_in::{commands, of_chat};
#[cfg(unix)]
use std::ffi::OsStr;

use {
    crate::{Chats, State, lock, recent},
    herdr_chat_protocol::Agent,
    install::Install,
    moonframe_providers::Handle,
    serde_json::{Value, json},
    sheprd_client::agent_manage::auth,
    sign_in::SignIn,
    std::{sync::mpsc, time::Duration},
};

/// What a message may ask for here.
pub(crate) const ACTIONS: &[&str] = &[
    // keep-sorted start
    "cancel_install",
    "cancel_sign_in",
    "install",
    "sign_in",
    "sign_in_code",
    // keep-sorted end
];

/// The ones a chat's own agent can be asked, given `chat`.
const OF_CHAT: &[&str] = &["cancel_sign_in", "sign_in", "sign_in_code"];

/// How long the provider waits, as it ends, for what it stopped.
const STOPPING: Duration = Duration::from_millis(500);

/// What setting up does on this computer, so a test can do none of it.
#[derive(Clone, Copy)]
pub(crate) struct Tools {
    /// The shell script that installs an agent, if one can.
    #[cfg(unix)]
    script: fn(Agent) -> Option<String>,
    signed_in: fn(Agent) -> bool,
    login: sign_in::Login,
    save_key: fn(Agent, &str) -> Result<(), String>,
    /// The agents used on this computer, the last one first (see `recent`).
    pub(crate) used: fn() -> Vec<Agent>,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            #[cfg(unix)]
            script: |agent| {
                use sheprd_client::agent_manage::install as recipes;
                recipes::is_installable(agent)
                    .then(|| recipes::unix_install_script(agent))
                    .flatten()
            },
            signed_in: auth::is_authenticated,
            login: sign_in::login,
            save_key: |agent, key| {
                auth::save_api_key(agent, key)
                    .map(drop)
                    .map_err(|error| error.to_string())
            },
            used: recent::used,
        }
    }
}

#[derive(Default)]
pub(crate) struct Setup {
    pub(crate) tools: Tools,
    /// Whether the last look for agents that ended could tell.
    looked: Option<bool>,
    /// Saved local sockets whose first connection has yet to finish.
    pub(crate) checking_moltis: std::collections::HashSet<String>,
    pub(crate) wake_moltis: Vec<(String, String)>,
    /// Looks begun, and the newest that ended: more begun is one running.
    looks: u64,
    ended: u64,
    installable: Vec<&'static str>,
    #[cfg(windows)]
    windows_commands: Option<Value>,
    install: Option<Install>,
    sign_in: Option<SignIn>,
    /// Tells a thread whether what it works on is still wanted.
    serial: u64,
}

impl Setup {
    /// A look for agents begins; its number is for [`Self::looked`].
    pub(crate) fn look(&mut self) -> u64 {
        self.looks += 1;
        self.looks
    }

    pub(super) fn superseded(&self, number: u64) -> bool {
        number <= self.ended || number < self.looks
    }

    /// The look `number` ended, having found `agents`, or not being able to
    /// tell; whether what is shared changed.
    pub(crate) fn looked(
        &mut self,
        number: u64,
        agents: Option<&[String]>,
        installable: Vec<&'static str>,
    ) -> bool {
        if self.superseded(number) {
            return false;
        }
        self.ended = number;
        let before = (self.looked.replace(agents.is_some()), self.looking());
        let mut changed = before != (self.looked, true) || self.installable != installable;
        self.installable = installable;
        #[cfg(windows)]
        {
            self.windows_commands = agents
                .is_none_or(|list| list.iter().all(|name| name == "moltis"))
                .then(windows::commands);
        }
        let Some(install) = self.install.as_mut().filter(|job| job.found_by(number)) else {
            return changed;
        };
        changed = true;
        if !agents.is_some_and(|agents| agents.iter().any(|name| name == install.agent.name())) {
            let name = install.agent.display_name();
            install.fail(format!("{name} was installed, but it can't be found here."));
            return changed;
        }
        let (agent, signed_in) = (install.agent, install.signed_in);
        self.install = None;
        if !signed_in {
            self.sign_in = Some(SignIn::offer(agent));
        }
        changed
    }

    /// Whether agents are being looked for and no look ended yet.
    pub(crate) fn first_look(&self) -> bool {
        self.looked.is_none() && self.looking()
    }

    fn looking(&self) -> bool {
        self.looks > self.ended
    }

    fn next(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    pub(crate) fn shared(&self) -> Value {
        let mut shared = json!({ "looking": self.looking(), "installable": self.installable });
        #[cfg(windows)]
        if let Some(commands) = &self.windows_commands {
            shared["windows_commands"] = commands.clone();
        }
        if let Some(could_tell) = self.looked {
            shared["looked"] = json!(if could_tell {
                "ready"
            } else {
                "failed"
            });
        }
        if let Some(install) = &self.install {
            shared["install"] = install.shared();
        }
        if let Some(sign_in) = &self.sign_in {
            shared["sign_in"] = sign_in.shared();
        }
        shared
    }

    /// Ends what runs, as the provider does; for [`wait`], once the state is
    /// unlocked.
    pub(crate) fn stop(&mut self) -> Vec<mpsc::Receiver<()>> {
        let install = self.install.take().and_then(Install::stop);
        let sign_in = self.sign_in.take().and_then(SignIn::stop);
        install.into_iter().chain(sign_in).collect()
    }
}

/// Waits, not for long, until what [`Setup::stop`] ended is gone: a program
/// the app leaves behind as it quits is one nobody stops.
pub(crate) fn wait(stopped: Vec<mpsc::Receiver<()>>) {
    for ended in stopped {
        // Nothing is sent: the thread's end hangs up.
        let _ = ended.recv_timeout(STOPPING);
    }
}

#[cfg(windows)]
pub(crate) use windows::installable;

#[cfg(unix)]
/// The agents [`Tools::script`] can install here. On a Mac without Node.js the
/// recipes that need it would only say so; on Linux they bring their own.
pub(crate) fn installable(tools: Tools, path: &OsStr) -> Vec<&'static str> {
    installable_on(tools, path, cfg!(target_os = "macos"))
}

#[cfg(unix)]
fn installable_on(tools: Tools, path: &OsStr, macos: bool) -> Vec<&'static str> {
    let node = !macos || moonframe_providers::program::find("npm", path).is_some();
    Agent::ALL
        .iter()
        .filter(|&&agent| (node || !needs_npm(agent)) && (tools.script)(agent).is_some())
        .map(|agent| agent.name())
        .collect()
}

// Native installers may also offer a best-effort npm adapter. Its absence
// still leaves a working CLI.
#[cfg(unix)]
fn needs_npm(agent: Agent) -> bool {
    use moonkit_agents::{Adapter, Catalog, Recipe};
    let recipe = Catalog::Sheprd
        .lookup(agent.name())
        .and_then(|entry| entry.unix_recipe());
    matches!(
        recipe,
        Some(
            Recipe::Npm { .. }
                | Recipe::Native {
                    adapter: Some(Adapter::Required(_)),
                    ..
                }
        )
    )
}

/// Whether `action`, in `message`, is for a chat's own agent.
pub(crate) fn asks_chat(action: &str, message: &Value) -> bool {
    OF_CHAT.contains(&action) && message.get("chat").is_some_and(Value::is_string)
}

fn agent_named(message: &Value, key: &str) -> Result<Agent, String> {
    let name = message.get(key).and_then(Value::as_str).unwrap_or_default();
    name.parse::<Agent>()
        .map_err(|_| format!("`{name}` is not an agent this app knows"))
}

impl Chats {
    /// One of [`ACTIONS`], when not for a chat.
    pub(crate) fn set_up(
        &mut self,
        host: &Handle,
        action: &str,
        message: &Value,
    ) -> Result<Option<Value>, String> {
        match action {
            "install" if self.program.is_none() => {
                return Err("Sheprd's chat program is not here to run an agent".to_owned());
            },
            "install" => self.install(host, agent_named(message, "install")?)?,
            "cancel_install" => {
                let stopped = lock(&self.state).setup.install.take();
                stopped.and_then(Install::stop);
            },
            "sign_in" => return self.sign_in(host, agent_named(message, "sign_in")?, message),
            "sign_in_code" => {
                let code = message.get("sign_in_code").and_then(Value::as_str);
                let mut state = lock(&self.state);
                let sign_in = state.setup.sign_in.as_mut();
                sign_in
                    .ok_or("no sign-in waits for a code")?
                    .code(code.unwrap_or_default())?;
            },
            _ => {
                let stopped = lock(&self.state).setup.sign_in.take();
                stopped.and_then(SignIn::stop);
            },
        }
        Ok(Some(json!({})))
    }

    /// After what setting up did on its threads: an agent just installed is
    /// looked for.
    pub(crate) fn tick_setup(&mut self, host: &Handle) {
        let changed = self.models.changed();
        let (looks, wakes) = {
            let mut state = lock(&self.state);
            if state.moltis_available() {
                self.models.refresh(&mut state, changed);
            } else {
                self.models.suspend();
            }
            let State { setup, dirty, .. } = &mut *state;
            let next = setup.looks + 1;
            let looks = setup.install.as_mut().is_some_and(|job| job.look(next));
            *dirty |= looks;
            let wakes = if setup.first_look() {
                Vec::new()
            } else {
                setup
                    .wake_moltis
                    .extract_if(.., |(_, id)| !setup.checking_moltis.contains(id))
                    .collect()
            };
            (looks, wakes)
        };
        for (owner, id) in wakes {
            if lock(&self.state).shown.rank(&id).is_some() {
                self.wake(host, &owner, &id);
            }
        }
        if changed || looks {
            self.look_for_agents(host);
        }
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
