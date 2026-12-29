//! What a mod's sessions open with beyond the folder and MCP servers:
//! `[settings.session.<mod>.<agent>]`, sent as `session/new`'s `_meta`. Each
//! adapter reads its own keys. Claude's takes `claudeCode.options`, so a mod
//! that only asks short questions can leave out the user's own MCP servers
//! and settings, which a session otherwise waits for.
//!
//! Only the settings say it, never a message: these options can loosen what
//! an agent may do.
//!
//! An MCP server named there may have a list for its `command`, the places
//! its program may be: the first that is there is started, and one that is
//! nowhere is left out.

use {
    moonframe_providers::program,
    serde_json::{Map, Value, json},
    std::{ffi::OsStr, path::Path},
};

/// Where Claude's adapter takes a session's MCP servers.
const SERVERS: &str = "/claudeCode/options/mcpServers";

/// `[settings] session`, by mod and then agent.
#[derive(Debug, Default)]
pub(crate) struct Sessions(Map<String, Value>);

impl Sessions {
    pub(crate) fn from_settings(settings: &Value) -> Self {
        let set = settings.get("session").and_then(Value::as_object);
        Self(set.cloned().unwrap_or_default())
    }

    /// What `agent`'s sessions for `owner` open with, programs looked for in
    /// `path`.
    pub(crate) fn of(&self, owner: &str, agent: &str, path: &OsStr) -> Option<Value> {
        let mut meta = self.0.get(owner)?.get(agent)?.clone();
        if let Some(servers) = meta.pointer_mut(SERVERS).and_then(Value::as_object_mut) {
            servers.retain(|name, server| {
                let there = locate(server, path);
                if !there {
                    tracing::info!("the MCP server {name} is not installed here");
                }
                there
            });
        }
        Some(meta)
    }
}

/// Puts the first program there is for a server's list of them: whether it
/// has one to start, as one with a single `command`, or none, is taken to.
fn locate(server: &mut Value, path: &OsStr) -> bool {
    let Some(places) = server.get("command").and_then(Value::as_array) else {
        return true;
    };
    let found = program::first(places.iter().filter_map(Value::as_str), path);
    let Some(found) = found.as_ref().and_then(|found| found.to_str()) else {
        return false;
    };
    server["command"] = json!(found);
    true
}

/// The permission mode a session takes before its first prompt (`mode`). An
/// agent left in its own may approve tools by itself, asking nobody: Claude's
/// `auto` does, and it starts in it unless its user's settings say otherwise.
pub(crate) fn mode(meta: Option<&Value>) -> Option<&str> {
    meta?.get("mode")?.as_str()
}

/// The parameters of `session/new`.
pub(crate) fn new(cwd: &Path, servers: &[Value], meta: Option<&Value>) -> Value {
    let mut params = json!({ "cwd": cwd, "mcpServers": servers });
    if let Some(meta) = meta {
        params["_meta"] = meta.clone();
        // Ours, not the adapter's.
        if let Some(meta) = params["_meta"].as_object_mut() {
            meta.remove("mode");
        }
    }
    params
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_session_opens_with_its_own_mods_and_agents_options() {
        let meta = json!({ "claudeCode": { "options": { "model": "haiku" } } });
        let sessions =
            Sessions::from_settings(&json!({ "session": { "shell": { "claude": meta } } }));
        let none = OsStr::new("");
        assert_eq!(sessions.of("shell", "claude", none), Some(meta.clone()));
        assert_eq!(sessions.of("shell", "codex", none), None);
        assert_eq!(sessions.of("feedback", "claude", none), None);

        let cwd = Path::new("/a");
        assert_eq!(new(cwd, &[], Some(&meta))["_meta"], meta);
        assert!(new(cwd, &[], None).get("_meta").is_none());
    }

    #[test]
    fn a_server_starts_where_its_program_is() {
        let here = std::env::current_exe().unwrap();
        let here = here.to_str().unwrap();
        let sessions = Sessions::from_settings(&json!({ "session": { "shell": { "claude": {
            "claudeCode": { "options": { "mcpServers": {
                "found": { "command": ["/nowhere/tool", here], "args": ["mcp"] },
                "gone": { "command": ["/nowhere/tool"] },
                "plain": { "command": "tool" },
                "remote": { "url": "https://example.com" },
            } } },
        } } } }));
        let meta = sessions.of("shell", "claude", OsStr::new("")).unwrap();
        assert_eq!(
            meta.pointer(SERVERS),
            Some(&json!({
                "found": { "command": here, "args": ["mcp"] },
                "plain": { "command": "tool" },
                "remote": { "url": "https://example.com" },
            }))
        );
    }
}
