//! Ask the app that owns this list. One private connection carries one
//! request and one decision. Nothing is published to mods or saved in chat.

use {
    crate::permissions::Rules,
    herdr_mcp::{
        Call,
        gateway::{Config, digest, valid_name},
    },
    moonframe_connections::Permission,
    moonframe_providers::mcp::socket,
    serde_json::json,
    std::{
        path::{Path, PathBuf},
        time::Duration,
    },
};

pub struct ToolCall {
    pub server: String,
    pub tool: String,
    pub agent: String,
    pub window: Option<String>,
    pub arguments: String,
}

fn address(config: &Config) -> Result<PathBuf, String> {
    let hash = digest(&config.path()).map_err(|error| error.to_string())?;
    Ok(socket::address(&format!("tools-{}.sock", &hash[..16])))
}

pub(super) fn ask(
    config: &Config,
    agent: &str,
    cwd: &Path,
    key: &str,
    call: &Call,
) -> Result<(), &'static str> {
    const UNAVAILABLE: &str =
        "This tool needs approval. No answer from the app, so the call was blocked.";
    let window = cwd
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| moonframe_core::chat_window(s));
    let mut arguments = serde_json::to_string(&call.arguments).map_err(|_| UNAVAILABLE)?;
    if arguments.len() > 4096 {
        arguments.truncate(arguments.floor_char_boundary(4096));
        arguments.push_str("… (remaining arguments omitted)");
    }
    let request = json!([agent, window, key, call.name, arguments]).to_string();
    let path = address(config).map_err(|_| UNAVAILABLE)?;
    match socket::ask_bounded(&path, &request, Duration::from_secs(640), 32) {
        Ok(answer) if answer.trim() == "yes" => Ok(()),
        Ok(answer) if answer.trim() == "no" => Err("The user declined this tool call."),
        _ => Err(UNAVAILABLE),
    }
}

pub(super) fn listen(
    config: Config,
    confirm: impl Fn(ToolCall) -> bool + Send + Sync + 'static,
) -> Result<socket::Listening, String> {
    let path = address(&config)?;
    socket::serve(&path, "mcp-approval", move |line| {
        let Some(call) = question(&config, line) else {
            return "unavailable".to_owned();
        };
        if confirm(call) {
            "yes"
        } else {
            "no"
        }
        .to_owned()
    })
}

fn question(config: &Config, line: &str) -> Option<ToolCall> {
    let (agent, window, key, name, arguments): (String, Option<String>, String, String, String) =
        serde_json::from_str(line).ok()?;
    let (server, tool) = name.split_once("__")?;
    if !valid_name(&agent)
        || !valid_tool(tool)
        || window
            .as_deref()
            .is_some_and(|id| !moonframe_core::chat_window(id))
        || arguments.len() > 4200
    {
        return None;
    }
    let settings = config.read().ok()?;
    let record = settings.find(server).ok()?;
    if !settings.trusted(record)
        || !record.server.allows(&agent)
        || record.key().ok()? != key
        || Rules::read(config).ok()?.permission(&key, tool) != Permission::Ask
    {
        return None;
    }
    Some(ToolCall {
        server: server.to_owned(),
        tool: tool.to_owned(),
        agent,
        window,
        arguments,
    })
}

pub(super) fn valid_tool(tool: &str) -> bool {
    (1..=128).contains(&tool.len())
        && tool
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}
