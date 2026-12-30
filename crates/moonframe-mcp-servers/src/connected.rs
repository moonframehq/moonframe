//! The servers as the app's connections: what its Settings list, and what
//! the user does there. Its calls run on Settings' own thread, on the same
//! file the provider writes, under its lock.

use {
    crate::{edit, look, sheprd, view},
    herdr_mcp::gateway::{Config, PRESETS},
    moonframe_connections::{Act, Connection, Fact, Service, State},
    moonframe_providers::Handle,
    serde_json::Value,
    std::{
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    },
};

pub(crate) const SERVICE: &str = "mcp";

pub(crate) struct Servers {
    pub(crate) config: Config,
    pub(crate) sheprd: Option<PathBuf>,
    pub(crate) host: Handle,
    pub(crate) changed: Arc<AtomicBool>,
}

impl Servers {
    fn review(&self, operation: &str, name: &str) -> Result<(), String> {
        let program = (self.sheprd.as_ref())
            .ok_or("Sheprd keeps MCP sign-ins: install it, then try again")?;
        sheprd::review(program, operation, name)
    }
}

impl Service for Servers {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        let status = (self.sheprd.as_ref()).and_then(|program| sheprd::status(program).ok());
        let view = view::view(
            Some(&self.config),
            self.sheprd.is_some(),
            status.as_ref(),
            None,
            None,
        );
        if let Some(error) = view["error"].as_str() {
            return Err(error.to_owned());
        }
        let servers = view["servers"].as_array().into_iter().flatten();
        Ok(servers.map(connection).collect())
    }

    fn act(&self, id: &str, act: Act) -> Result<(), String> {
        let done = match act {
            Act::Turn(on) => edit::enable(&self.config, id, on),
            Act::Disconnect => match edit::remove(&self.config, id)? {
                edit::Removed::Done => Ok(()),
                edit::Removed::SignedIn => self.review("remove", id),
            },
            Act::SignIn => self.review("sign-in", id),
            _ => Err("a server can't do that".to_owned()),
        };
        self.changed.store(true, Ordering::Release);
        self.host.wake();
        done
    }

    /// One at an address has nothing here but its line in the settings. What
    /// a command runs may be anywhere on this computer.
    fn disk(&self, id: &str) -> Option<u64> {
        let view = view::view(Some(&self.config), self.sheprd.is_some(), None, None, None);
        let servers = view["servers"].as_array()?;
        let server = servers.iter().find(|server| server["name"] == id)?;
        (server["kind"] == "http").then_some(0)
    }

    fn importable(&self) -> bool {
        let Ok(found) = herdr_mcp::gateway::sourced_candidates() else {
            return false;
        };
        // Without those added already.
        let view = view::view(
            Some(&self.config),
            self.sheprd.is_some(),
            None,
            Some(&found),
            None,
        );
        view["imports"]
            .as_array()
            .is_some_and(|imports| !imports.is_empty())
    }
}

/// A row of `app.mcp.servers` as a connection.
fn connection(server: &Value) -> Connection {
    let text = |key: &str| server[key].as_str().unwrap_or_default();
    let http = text("kind") == "http";
    let state = match text("state") {
        "approval" => State::Failed("Approve it in Sheprd's Settings, under MCP.".to_owned()),
        // Sheprd did not say: signing in tries again, or says it is missing.
        "sign_in" | "unknown" => State::SignIn,
        _ => State::Connected,
    };
    let mut facts = vec![Fact::new(
        if http {
            "Address"
        } else {
            "Command"
        },
        text("target"),
    )];
    if let Some(tools) = server["tools"].as_u64() {
        facts.push(Fact::new("Tools", tools.to_string()));
    }
    let look = look::look(text("preset"));
    let icon = look.map_or(
        if http {
            "globe"
        } else {
            "terminal"
        },
        |look| look.icon,
    );
    // Added as its preset is. One the user named, or a second, keeps its own.
    let preset = PRESETS
        .iter()
        .find(|preset| preset.id == text("preset") && preset.id == text("name"));
    let title = preset.map_or(text("name"), |preset| preset.name);
    Connection {
        icon: icon.to_owned(),
        color: look.map(|look| look.color.to_owned()),
        // Only Sheprd turns on what it has not approved.
        on: (text("state") != "approval").then(|| server["enabled"] == true),
        everyone: true,
        state,
        facts,
        ..Connection::new(text("name"), SERVICE, title)
    }
}
