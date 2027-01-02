//! The `mcp` native provider: the user's own MCP servers (Linear, Notion,
//! Playwright, a command, any Streamable HTTP server), as this app keeps them
//! in a list of its own ([`own`]). Every chat of the app gets them through
//! one gateway server, `moonframe-gateway`, that the app itself runs
//! (`moonframe mcp servers`). The list, sign-ins and gateway are made by the
//! crates Sheprd's are, and share nothing with it: each app has its own.
//!
//! Messages (only from mods in provider.toml's `[settings] managers`), each
//! answered `{ reply = id, action, ok, error? }` when it carries an `id`, or
//! an `account`, which stands in for it:
//! - `{ add = "<preset id>" }`, or `{ add = { name?, url } }`, `{ add = {
//!   name?, command, args? } }`, or `{ add = { service, client_id, read_only? }
//!   }` for a preset with `own_app`, all answered with the `name` it got; one with a
//!   `url` may say how it signs in, `auth = "none" | "oauth" | "bearer" |
//!   "header"`, with `header` or `client_id`; `{ import = "<name>", source? }` adds one `imports`
//!   lists, the first of that name unless `source` says whose. It is off when it
//!   is there, and a `limited` one goes to no chat until switched on for it.
//! - `{ enable = "<name>" }`, `{ disable = "<name>" }`, `{ remove = "<name>" }`.
//! - `{ switch = "<name>", chat = "window-3", on = false }`: for that chat
//!   alone, by the folder it works in; `{ forget = "window-3" }` drops what
//!   was switched for it.
//! - `{ sign_in = "<name>", binding }` opens the user's browser, and is answered at
//!   once: `app.mcp` says how it goes. `{ cancel = "<name>", binding }` ends it, and
//!   `{ sign_out = "<name>" }` drops the sign-in or key, and has the service end
//!   the sign-in.
//! - `{ account = "<name>", token = "…" }`, or `fields = { [key] = "…" }` for
//!   one with `keys`: what the user typed. With `account`, `sign_in`, `cancel`
//!   and `sign_out` may be `true`, as the `sign-in` component sends them.
//!   Require the displayed row's `binding` with credentials, cancellation and browser starts
//!   to reject changes between viewing and submitting the form.
//! - `{ look = true }`: everything again, with the tools of each server, and
//!   the servers found in other apps' settings (`imports`). A view sends it
//!   as it opens.
//! - Anything else publishes the list again.
//!
//! `app.mcp` is `{ available, error?, active, servers, presets, imports?,
//! chats }`; see [`view`].

// keep-sorted start
mod approval;
mod apps;
mod chats;
pub mod configuration_set;
mod connected;
mod edit;
mod gateway;
mod look;
mod own;
mod own_app;
mod permissions;
mod sign_in;
mod state;
#[cfg(test)]
mod tests;
mod view;
// keep-sorted end

pub use {
    approval::ToolCall,
    apps::{document as app_document, stdio as app_stdio},
    own::{GATEWAY, serve, server},
};

use {
    crate::{
        own::Found,
        sign_in::SignIns,
        state::{Known, Tools},
    },
    herdr_mcp::gateway::Config,
    moonframe_connections::{Added, shared},
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, from_json, to_json},
    serde_json::{Value, json},
    std::{
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    },
};

pub fn native() -> Box<dyn Native> {
    Box::new(Provider::new(
        own::config(),
        SignIns::new(Arc::new(sign_in::browser)),
    ))
}

/// Install the host's native one-shot approval dialog.
pub fn native_with_approval(confirm: fn(ToolCall) -> bool) -> Box<dyn Native> {
    let mut provider = Provider::new(own::config(), SignIns::new(Arc::new(sign_in::browser)));
    provider.confirm = Some(confirm);
    Box::new(provider)
}

/// What one message asks.
const ACTIONS: &[&str] = &[
    // keep-sorted start
    "add", "cancel", "disable", "enable", "fields", "forget", "import", "remove", "sign_in",
    "sign_out", "switch", "token",
    // keep-sorted end
];

/// Those after which a server may be ready to say what tools it has. A browser
/// sign-in (`sign_in` alone) asks at its own end.
const READY_AFTER: &[&str] = &["add", "enable", "fields", "import", "sign_in", "token"];

struct Provider {
    config: Config,
    managers: Mods,
    /// The folder of the chats' windows, or `None` in an app without the
    /// user's own.
    mods: Option<PathBuf>,
    signs: SignIns,
    tools: Tools,
    known: Known,
    /// What other apps' settings have, once a view looked.
    imports: Option<Vec<Found>>,
    /// In the app's connections while it runs.
    added: Option<Added>,
    confirm: Option<fn(ToolCall) -> bool>,
    apps: Option<apps::Apps>,
    approvals: Option<moonframe_providers::mcp::socket::Listening>,
    /// The list, a sign-in or a server's tools changed since they were
    /// published.
    changed: Arc<AtomicBool>,
}

impl Provider {
    fn new(config: Config, signs: SignIns) -> Self {
        Self {
            config,
            managers: Mods::default(),
            mods: None,
            signs,
            tools: Tools::default(),
            known: Known::default(),
            imports: None,
            added: None,
            confirm: None,
            apps: None,
            approvals: None,
            changed: Arc::default(),
        }
    }

    fn servers(&self, host: &Handle) -> connected::Servers {
        connected::Servers {
            config: self.config.clone(),
            signs: self.signs.clone(),
            tools: self.tools.clone(),
            host: host.clone(),
            changed: Arc::clone(&self.changed),
        }
    }

    fn publish(&self, host: &Handle) {
        let mut view = view::view(
            Some(&self.config),
            &self.known,
            self.imports.as_deref(),
            self.mods.as_deref(),
        );
        if let Some(apps) = &self.apps {
            apps.publish(&mut view);
        }
        host.publish_json(&view);
    }

    /// Reads again what a change to the list, a sign-in or its end changes.
    fn refresh(&mut self) {
        self.known = Known::read(&self.config, &self.signs, &self.tools);
    }

    /// Answers with the name of a server it added.
    fn act(
        &mut self,
        host: &Handle,
        action: &str,
        message: &Value,
    ) -> Result<Option<edit::Created>, String> {
        let config = &self.config;
        // A `sign-in` says whose it is in `account`.
        let name = || {
            (message.get(action).and_then(Value::as_str))
                .filter(|_| !matches!(action, "fields" | "token"))
                .or_else(|| message.get("account").and_then(Value::as_str))
                .ok_or(format!("`{action}` takes a server's name"))
        };
        // Pass this same record through to the gateway, which rechecks it
        // under its lock. A second name lookup here could target a replacement.
        let reviewed = || {
            let record = edit::find(config, name()?)?;
            let key = record.key().map_err(|error| own::told(&error))?;
            if !record.server.enabled || message["binding"] != view::opaque(&key) {
                return Err(
                    "This server changed. Check the destination and sign in again.".to_owned(),
                );
            }
            Ok(record)
        };
        let mods =
            || (self.mods.as_deref()).ok_or("this app has no folder of the user's for chats");
        let done = match action {
            "add" => {
                return edit::add(config, message.get("add").unwrap_or(&Value::Null)).map(Some);
            },
            "forget" => {
                let window = name()?;
                apps::forget(window);
                chats::forget(config, mods()?, window)
            },
            "switch" => {
                let chat = message.get("chat").and_then(Value::as_str);
                let on = message.get("on").and_then(Value::as_bool);
                let (Some(chat), Some(on)) = (chat, on) else {
                    return Err("`switch` takes `chat` and `on`".to_owned());
                };
                chats::switch(config, mods()?, chat, name()?, on)
            },
            "import" => {
                let name = name()?;
                let source = message.get("source").and_then(Value::as_str);
                let found = self
                    .imports
                    .iter()
                    .flatten()
                    .find(|found| match source {
                        Some(source) => source == found.source && found.server.name == name,
                        // Two agents may have one of a name: its id tells.
                        None => view::import_id(found) == name,
                    })
                    .ok_or(format!("no server `{name}` to import"))?;
                return edit::import(config, found).map(Some);
            },
            "enable" | "disable" => edit::enable(config, name()?, action == "enable"),
            "remove" => {
                let name = name()?;
                self.signs.cancel(name);
                edit::remove(config, name)
            },
            "sign_in" => match message.get("fields") {
                Some(typed) => edit::keep(config, &reviewed()?, typed),
                None => self.servers(host).sign_in(reviewed()?),
            },
            "fields" | "token" => edit::keep(config, &reviewed()?, &message[action]),
            "cancel" => self
                .signs
                .cancel_attempt(name()?, message["binding"].as_str()),
            "sign_out" => {
                let name = name()?;
                self.signs.cancel(name);
                edit::sign_out(config, name)
            },
            _ => Err(format!("unknown action `{action}`")),
        };
        done.map(|()| None)
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        // Out of Settings first, which could start another.
        self.added = None;
        self.signs.stop();
    }
}

impl Native for Provider {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.managers = Mods::from_settings(host.settings(), "managers");
        self.mods = chats::mods();
        self.apps = self
            .mods
            .clone()
            .and_then(|mods| apps::Apps::start(host, self.config.clone(), mods));
        if let Some(confirm) = self.confirm {
            self.approvals = approval::listen(self.config.clone(), confirm)
                .inspect_err(|error| tracing::warn!("MCP approval requests unavailable: {error}"))
                .ok();
        }
        own::opened(&self.config);
        moonframe_providers::mcp::keeps_own_servers();
        // One started ahead before this has Sheprd's servers, not these.
        moonframe_providers::mcp::changed();
        if let Some(mods) = self.mods.clone() {
            // The `chat` provider's, as it starts one: saved before it answers,
            // so no prompt reaches an agent that has a server switched off.
            let config = self.config.clone();
            let (host, changed) = (host.clone(), Arc::clone(&self.changed));
            moonframe_providers::mcp::offer_pick(Box::new(move |chat, picks| {
                chats::begin(&config, &mods, chat, picks)?;
                apps::forget(chat);
                changed.store(true, Ordering::Release);
                host.wake();
                Ok(())
            }));
        }
        self.added = Some(shared().add(connected::SERVICE, self.servers(host)));
        self.refresh();
        self.publish(host);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    /// Woken by Settings, once it changed the list, and by a sign-in's end.
    fn tick(&mut self, host: &Handle) {
        let delivered = self.apps.as_ref().is_some_and(apps::Apps::changed);
        if self.changed.swap(false, Ordering::AcqRel) {
            self.refresh();
            self.publish(host);
            shared().changed();
            // A chat started ahead was offered what was on before.
            moonframe_providers::mcp::changed();
        } else if delivered {
            self.publish(host);
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
        if message.get("look").is_some() {
            // Reading other apps' settings is for the managers to ask.
            if self.managers.allows(from) {
                self.refresh();
                self.imports = Some(own::found());
                self.servers(host).count_tools();
            }
            self.publish(host);
            return;
        }
        let Some(action) = ACTIONS
            .iter()
            .copied()
            .find(|key| message.get(*key).is_some())
        else {
            self.publish(host);
            return;
        };
        let result = if self.managers.allows(from) {
            let result = self.act(host, action, &message);
            // One chat's switch changes nothing else of a server.
            if !matches!(action, "forget" | "switch") {
                self.refresh();
                shared().changed();
                moonframe_providers::mcp::changed();
            }
            // One that is ready now, by its key or as it needs none.
            if result.is_ok() && READY_AFTER.contains(&action) {
                self.servers(host).count_tools();
            }
            result
        } else {
            Err(format!(
                "`{from}` may not change MCP servers: only the mods in providers/mcp's `managers` may"
            ))
        };
        if let Err(error) = &result {
            tracing::info!("mcp: {action} from {from}: {error}");
        }
        self.publish(host);
        let id = message.get("id").filter(|id| !id.is_null());
        if let Some(id) = id.or_else(|| message.get("account")) {
            let mut answer = json!({ "reply": id, "action": action, "ok": result.is_ok() });
            match result {
                Ok(Some(edit::Created { name, binding })) => {
                    answer["name"] = name.into();
                    answer["binding"] = binding.into();
                },
                Ok(None) => {},
                Err(error) => answer["error"] = error.into(),
            }
            if let Ok(data) = from_json(&answer) {
                host.send(from, data);
            }
        }
    }
}
