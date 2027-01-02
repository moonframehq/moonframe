//! The servers as the app's connections: what its Settings list, and what
//! the user does there. Its calls run on Settings' own thread, on the same
//! file the provider writes, under its lock.

use {
    crate::{
        edit, look, own, permissions,
        sign_in::SignIns,
        state::{Known, Tools},
        view,
    },
    herdr_mcp::gateway::{Auth, Config, PRESETS, Record},
    moonframe_connections::{Act, Connection, Fact, Service, State, ToolAction},
    moonframe_providers::Handle,
    serde_json::Value,
    std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(crate) const SERVICE: &str = "mcp";

pub(crate) struct Servers {
    pub(crate) config: Config,
    pub(crate) signs: SignIns,
    pub(crate) tools: Tools,
    pub(crate) host: Handle,
    pub(crate) changed: Arc<AtomicBool>,
}

impl Servers {
    /// What tells the provider to read and publish again.
    fn told(&self) -> impl Fn() + Send + use<> {
        let (host, changed) = (self.host.clone(), Arc::clone(&self.changed));
        move || {
            changed.store(true, Ordering::Release);
            host.wake();
        }
    }

    /// Opens the browser for `record`, and answers before the user is done.
    pub(crate) fn sign_in(&self, record: Record) -> Result<(), String> {
        let name = &record.server.name;
        if record.server.auth != Auth::Oauth {
            return Err(format!("`{name}` takes a key, not a browser sign-in"));
        }
        let again = Self {
            config: self.config.clone(),
            signs: self.signs.clone(),
            tools: self.tools.clone(),
            host: self.host.clone(),
            changed: Arc::clone(&self.changed),
        };
        self.signs.start(self.config.clone(), record, move || {
            again.told()();
            again.count_tools();
        })
    }

    pub(crate) fn count_tools(&self) {
        self.tools.ask(&self.config, self.told());
    }

    fn view(&self) -> Value {
        let known = Known::read(&self.config, &self.signs, &self.tools);
        view::view(Some(&self.config), &known, None, None)
    }
}

impl Service for Servers {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        let view = self.view();
        if let Some(error) = view["error"].as_str() {
            return Err(error.to_owned());
        }
        let servers = view["servers"].as_array().into_iter().flatten();
        let rules = permissions::Rules::read(&self.config);
        Ok(servers
            .map(|server| {
                let mut row = connection(server);
                if let Some(binding) = server["binding"].as_str()
                    && server["state"] != "signing_in"
                {
                    row.tools = Some(permissions::settings(
                        &rules,
                        binding,
                        server["kind"] == "command",
                        &self.tools,
                    ));
                }
                row
            })
            .collect())
    }

    fn configure_tools(&self, id: &str, binding: &str, action: ToolAction) -> Result<(), String> {
        let discover = matches!(action, ToolAction::Discover);
        permissions::configure(&self.config, &self.tools, id, binding, action)?;
        if discover {
            self.told()();
        } else {
            moonframe_connections::shared().changed();
        }
        Ok(())
    }

    fn act(&self, id: &str, act: Act) -> Result<(), String> {
        let done = match act {
            Act::Turn(on) => edit::enable(&self.config, id, on),
            Act::Disconnect => {
                self.signs.cancel(id);
                edit::remove(&self.config, id)
            },
            _ => Err("a server can't do that".to_owned()),
        };
        self.told()();
        if done.is_ok() && matches!(act, Act::Turn(true)) {
            self.count_tools();
        }
        done
    }

    /// One at an address has nothing here but its line in the settings. What
    /// a command runs may be anywhere on this computer.
    fn disk(&self, id: &str) -> Option<u64> {
        let record = edit::find(&self.config, id).ok()?;
        record.server.url.is_some().then_some(0)
    }

    fn importable(&self) -> bool {
        // Without those added already.
        let view = view::view(
            Some(&self.config),
            &Known::default(),
            Some(&own::found()),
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
        "unknown" => State::Failed(text("problem").to_owned()),
        "sign_in" | "signing_in" => State::SignIn,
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
    if text("state") == "signing_in" {
        facts.push(Fact::new("Sign-in", "Finish it in your browser"));
    } else if text("state") != "unknown"
        && let Some(why) = server["problem"].as_str()
    {
        facts.push(Fact::new("Last sign-in", why));
    }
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
        on: Some(server["enabled"] == true),
        // The app's form carries the reviewed destination for every method.
        form: true,
        everyone: true,
        state,
        facts,
        ..Connection::new(text("name"), SERVICE, title)
    }
}
