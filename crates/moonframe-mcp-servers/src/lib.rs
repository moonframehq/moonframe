//! The `mcp` native provider: the user's own MCP servers (Linear, Notion,
//! Playwright, a command, any Streamable HTTP server), as Sheprd keeps them
//! in its `mcp.toml`. Every chat Sheprd's `sheprd-acp` runs, an app's chats
//! too, gets them through one gateway server, `sheprd-gateway`, so there is
//! one list for Sheprd and every app here.
//!
//! What needs no credential this provider writes itself: adding a server
//! (a preset, one found in Claude's or Codex's settings, or one by hand),
//! turning one on or off, removing one that has no sign-in. What touches a
//! credential (signing in or out, removing a signed-in server) it hands to
//! Sheprd's own `sheprd mcp servers`, which keeps them in the Keychain under
//! its name: an app here reading them would make macOS ask the user.
//!
//! Messages (only from mods in provider.toml's `[settings] managers`), each
//! answered `{ reply = id, action, ok, error? }` when it carries an `id`:
//! - `{ add = "<preset id>" }`, or `{ add = { name?, url } }`, `{ add = {
//!   name?, command, args? } }`, or `{ add = { service, client_id } }` for a
//!   preset with `own_app`, all answered with the `name` it got; one with a
//!   `url` may say how it signs in, `auth = "none" | "oauth" | "bearer" |
//!   "header"`, with `header` or `client_id`; `{ import = "<name>", source? }` adds one `imports`
//!   lists, the first of that name unless `source` says whose.
//! - `{ enable = "<name>" }`, `{ disable = "<name>" }`, `{ remove = "<name>" }`.
//! - `{ switch = "<name>", chat = "window-3", on = false }`: for that chat
//!   alone, by the folder it works in; `{ forget = "window-3" }` drops what
//!   was switched for it.
//! - `{ sign_in = "<name>" }`, `{ sign_out = "<name>" }`: Sheprd's.
//! - `{ look = true }`: everything again, with what Sheprd says of each
//!   server's sign-in and tools, and the servers found in other agents'
//!   settings (`imports`). A view sends it as it opens.
//! - Anything else publishes the list again.
//!
//! `app.mcp` is `{ available, error?, sheprd, active, servers, presets,
//! imports?, chats }`; see [`view`].

mod chats;
mod connected;
mod edit;
mod own_app;
mod sheprd;
#[cfg(test)]
mod tests;
mod view;

use {
    herdr_mcp::gateway::{Config, Server},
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
    Box::new(Provider::new(Config::local().ok(), sheprd::find()))
}

/// What one message asks.
const ACTIONS: &[&str] = &[
    // keep-sorted start
    "add", "disable", "enable", "forget", "import", "remove", "sign_in", "sign_out",
    "switch",
    // keep-sorted end
];

struct Provider {
    /// Sheprd's settings, or `None` where its folder is unknown.
    config: Option<Config>,
    /// Sheprd's command, when it is installed.
    sheprd: Option<PathBuf>,
    managers: Mods,
    /// The folder of the chats' windows, or `None` in an app without the
    /// user's own.
    mods: Option<PathBuf>,
    /// What Sheprd last said of each server, by name.
    status: Option<sheprd::Status>,
    /// What other agents' settings have, once a view looked.
    imports: Option<Vec<(&'static str, Server)>>,
    /// In the app's connections while it runs.
    added: Option<Added>,
    /// Settings changed the list since it was published.
    changed: Arc<AtomicBool>,
}

impl Provider {
    fn new(config: Option<Config>, sheprd: Option<PathBuf>) -> Self {
        Self {
            config,
            sheprd,
            managers: Mods::default(),
            mods: None,
            status: None,
            imports: None,
            added: None,
            changed: Arc::default(),
        }
    }

    fn publish(&self, host: &Handle) {
        host.publish_json(&view::view(
            self.config.as_ref(),
            self.sheprd.is_some(),
            self.status.as_ref(),
            self.imports.as_deref(),
            self.mods.as_deref(),
        ));
    }

    fn look(&mut self) {
        self.refresh();
        self.imports = herdr_mcp::gateway::sourced_candidates().ok();
    }

    /// Asks Sheprd again what it says of each server: a change to the list
    /// (on, off, added, signed in) changes it, and a status kept from before
    /// would show a server's old state.
    fn refresh(&mut self) {
        self.status = self.sheprd.as_ref().and_then(|program| {
            sheprd::status(program)
                .inspect_err(|error| tracing::debug!("mcp: sheprd status: {error}"))
                .ok()
        });
    }

    /// Answers with the name of a server it added.
    fn act(&mut self, action: &str, message: &Value) -> Result<Option<String>, String> {
        let config = self
            .config
            .as_ref()
            .ok_or("Sheprd's settings folder is unknown here")?;
        let name = || {
            message
                .get(action)
                .and_then(Value::as_str)
                .ok_or(format!("`{action}` takes a server's name"))
        };
        let mods =
            || (self.mods.as_deref()).ok_or("this app has no folder of the user's for chats");
        let done = match action {
            "add" => {
                return edit::add(config, message.get("add").unwrap_or(&Value::Null)).map(Some);
            },
            "forget" => chats::forget(config, mods()?, name()?),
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
                    .find(|(from, server)| match source {
                        Some(source) => source == *from && server.name == name,
                        // Two agents may have one of a name: its id tells.
                        None => view::import_id(from, server) == name,
                    })
                    .map(|(_, server)| server.clone())
                    .ok_or(format!("no server `{name}` to import"))?;
                return edit::put_new(config, found).map(Some);
            },
            "enable" | "disable" => edit::enable(config, name()?, action == "enable"),
            "remove" => match edit::remove(config, name()?)? {
                edit::Removed::Done => Ok(()),
                edit::Removed::SignedIn => self.with_sheprd("remove", name()?),
            },
            "sign_in" => self.with_sheprd("sign-in", name()?),
            "sign_out" => self.with_sheprd("sign-out", name()?),
            _ => Err(format!("unknown action `{action}`")),
        };
        done.map(|()| None)
    }

    /// Hands `operation` on server `name` to Sheprd, which shows it in its
    /// Settings > MCP and keeps the credentials.
    fn with_sheprd(&mut self, operation: &str, name: &str) -> Result<(), String> {
        let program = self
            .sheprd
            .as_ref()
            .ok_or("Sheprd keeps MCP sign-ins: install it, then try again")?;
        sheprd::review(program, operation, name)
    }
}

impl Native for Provider {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.managers = Mods::from_settings(host.settings(), "managers");
        self.mods = chats::mods();
        if let (Some(config), Some(mods)) = (self.config.clone(), self.mods.clone()) {
            // The `chat` provider's, as it starts one: saved before it answers,
            // so no prompt reaches an agent that has a server switched off.
            let (host, changed) = (host.clone(), Arc::clone(&self.changed));
            moonframe_providers::mcp::offer_pick(Box::new(move |chat, picks| {
                chats::begin(&config, &mods, chat, picks)?;
                changed.store(true, Ordering::Release);
                host.wake();
                Ok(())
            }));
        }
        if let Some(config) = self.config.clone() {
            let servers = connected::Servers {
                config,
                sheprd: self.sheprd.clone(),
                host: host.clone(),
                changed: Arc::clone(&self.changed),
            };
            self.added = Some(shared().add(connected::SERVICE, servers));
        }
        self.publish(host);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    /// Woken by Settings, once it changed the list.
    fn tick(&mut self, host: &Handle) {
        if self.changed.swap(false, Ordering::AcqRel) {
            self.refresh();
            self.publish(host);
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
        if message.get("look").is_some() {
            // Reading other agents' settings is for the managers to ask.
            if self.managers.allows(from) {
                self.look();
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
            let result = self.act(action, &message);
            // One chat's switch changes nothing Sheprd says of a server.
            if !matches!(action, "forget" | "switch") {
                self.refresh();
                shared().changed();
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
        if let Some(id) = message.get("id").filter(|id| !id.is_null()) {
            let mut answer = json!({ "reply": id, "action": action, "ok": result.is_ok() });
            match result {
                Ok(Some(name)) => answer["name"] = name.into(),
                Ok(None) => {},
                Err(error) => answer["error"] = error.into(),
            }
            if let Ok(data) = from_json(&answer) {
                host.send(from, data);
            }
        }
    }
}
