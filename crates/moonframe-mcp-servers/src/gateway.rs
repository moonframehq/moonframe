//! Wrap the gateway's actual MCP handler. Its own access checks, credential
//! handling, upstream pooling and untyped results still apply. A list is
//! advisory: callers can cache names or issue tools/call without listing.

mod transport;

use {
    crate::{
        approval,
        own::GATEWAY,
        permissions::{self, Rules},
    },
    herdr_mcp::{
        Call, Handler, ServerInfo, Tool, ToolResult, UnknownTool,
        gateway::{Config, Host, folder_id},
    },
    moonframe_connections::Permission,
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        hash::{DefaultHasher, Hash as _, Hasher as _},
        io::{self, BufReader},
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    },
};

pub(super) fn serve(config: Config, title: &str, agent: String) -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let inner = Host::new(config.clone()).handler(agent.clone(), cwd.clone());
    let info = ServerInfo {
        name: GATEWAY.to_owned(),
        title: Some(format!("{title} MCP gateway")),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    transport::serve(
        info,
        BufReader::new(io::stdin()),
        io::stdout(),
        Gateway::new(config, agent, cwd, inner).with_apps(crate::apps::destination()),
    )
    .map_err(|error| error.to_string())
}

pub(super) struct Gateway<H> {
    config: Config,
    agent: String,
    cwd: PathBuf,
    inner: H,
    apps: Option<uuid::Uuid>,
    cancelled: Arc<AtomicBool>,
}

impl<H> Gateway<H> {
    pub(super) fn new(config: Config, agent: String, cwd: PathBuf, inner: H) -> Self {
        Self {
            config,
            agent,
            cwd,
            inner,
            apps: None,
            cancelled: Arc::default(),
        }
    }

    pub(super) fn with_apps(mut self, destination: Option<uuid::Uuid>) -> Self {
        self.apps = destination;
        self
    }

    /// Check the connection and chat before asking the user, too. In
    /// particular, a blocked chat must never be able to trigger a dialog.
    fn access(&self, name: &str) -> Result<(String, Permission), &'static str> {
        const UNAVAILABLE: &str = "This MCP tool is unavailable to this chat.";
        let (server, tool) = name.split_once("__").ok_or(UNAVAILABLE)?;
        let settings = self.config.read().map_err(|_| UNAVAILABLE)?;
        let record = settings.find(server).map_err(|_| UNAVAILABLE)?;
        let target = &record.server;
        if !approval::valid_tool(tool)
            || !settings.trusted(record)
            || !target.allows(&self.agent)
            || (!target.tools.is_empty() && !target.tools.contains(tool))
            || settings.policies.get(&record.id).is_some_and(|policy| {
                (!policy.future || !policy.folders.is_empty())
                    && !folder_id(&self.cwd).is_ok_and(|id| policy.permits(&id))
            })
        {
            return Err(UNAVAILABLE);
        }
        let key = record.key().map_err(|_| UNAVAILABLE)?;
        let rules = Rules::read(&self.config)
            .map_err(|_| "Cannot read MCP tool permissions. Call blocked.")?;
        let permission = rules.permission(&key, tool);
        Ok((key, permission))
    }

    fn authorize(&self, call: &Call) -> Result<String, &'static str> {
        let (key, permission) = self.access(&call.name)?;
        match permission {
            Permission::Deny => return Err("Tool denied in Settings → Connections."),
            Permission::Ask => {
                approval::ask(&self.config, &self.agent, &self.cwd, &key, call)?;
                // A yes only belongs to the request and destination shown.
                if self.access(&call.name)? != (key.clone(), permission) {
                    return Err("The connection or tool permission changed. Call blocked.");
                }
            },
            Permission::Allow => {},
        }
        if self.cancelled.load(Ordering::Acquire) {
            return Err("Call cancelled.");
        }
        Ok(key)
    }
}

impl<H: Handler> Handler for Gateway<H> {
    fn begin_request(&mut self, cancelled: Arc<AtomicBool>) {
        self.cancelled = cancelled.clone();
        self.inner.begin_request(cancelled);
    }

    fn end_request(&mut self) {
        self.inner.end_request();
    }

    fn tools_revision(&self) -> Option<u64> {
        let mut hash = DefaultHasher::new();
        self.inner.tools_revision().hash(&mut hash);
        if let Ok(meta) = std::fs::metadata(permissions::path(&self.config)) {
            meta.len().hash(&mut hash);
            meta.modified().ok().hash(&mut hash);
        }
        Some(hash.finish())
    }

    fn tools(&mut self) -> Vec<Tool> {
        let mut tools = self.inner.tools();
        let (Ok(settings), Ok(rules)) = (self.config.read(), Rules::read(&self.config)) else {
            return Vec::new();
        };
        let keys: BTreeMap<_, _> = settings
            .active()
            .filter_map(|record| Some((record.server.name.as_str(), record.key().ok()?)))
            .collect();
        tools.retain(|tool| {
            let Some((server, tool)) = tool.name.split_once("__") else {
                return false;
            };
            keys.get(server)
                .is_some_and(|key| rules.permission(key, tool) != Permission::Deny)
        });
        tools
    }

    fn call(&mut self, call: Call) -> Result<ToolResult, UnknownTool> {
        self.call_value(call)
            .and_then(|value| serde_json::from_value(value).map_err(|_| UnknownTool))
    }

    fn call_value(&mut self, call: Call) -> Result<Value, UnknownTool> {
        let key = match self.authorize(&call) {
            Ok(key) => key,
            Err(why) => return Ok(json!(ToolResult::error(why))),
        };
        let Some(destination) = self.apps else {
            return self.inner.call_value(call);
        };
        let mut result = self.inner.call_value(call.clone())?;
        if !self.cancelled.load(Ordering::Acquire) {
            crate::apps::deliver(
                destination,
                &self.agent,
                &self.cwd,
                &key,
                &call,
                &mut result,
            );
        }
        Ok(result)
    }
}
