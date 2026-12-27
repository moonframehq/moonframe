//! What a mod's sessions open with beyond the folder and MCP servers:
//! `[settings.session.<mod>.<agent>]`, sent as `session/new`'s `_meta`. Each
//! adapter reads its own keys. Claude's takes `claudeCode.options`, so a mod
//! that only asks short questions can leave out the user's own MCP servers
//! and settings, which a session otherwise waits for.
//!
//! Only the settings say it, never a message: these options can loosen what
//! an agent may do.

use {
    serde_json::{Map, Value, json},
    std::path::Path,
};

/// `[settings] session`, by mod and then agent.
#[derive(Debug, Default)]
pub(crate) struct Sessions(Map<String, Value>);

impl Sessions {
    pub(crate) fn from_settings(settings: &Value) -> Self {
        let set = settings.get("session").and_then(Value::as_object);
        Self(set.cloned().unwrap_or_default())
    }

    /// What `agent`'s sessions for `owner` open with.
    pub(crate) fn of(&self, owner: &str, agent: &str) -> Option<Value> {
        self.0.get(owner)?.get(agent).cloned()
    }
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
mod tests {
    use super::*;

    #[test]
    fn a_session_opens_with_its_own_mods_and_agents_options() {
        let meta = json!({ "claudeCode": { "options": { "model": "haiku" } } });
        let sessions =
            Sessions::from_settings(&json!({ "session": { "shell": { "claude": meta } } }));
        assert_eq!(sessions.of("shell", "claude"), Some(meta.clone()));
        assert_eq!(sessions.of("shell", "codex"), None);
        assert_eq!(sessions.of("feedback", "claude"), None);

        let cwd = Path::new("/a");
        assert_eq!(new(cwd, &[], Some(&meta))["_meta"], meta);
        assert!(new(cwd, &[], None).get("_meta").is_none());
    }
}
