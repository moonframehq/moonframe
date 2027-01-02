//! `moonframe mcp accounts`: a Model Context Protocol server over stdio
//! with the tools an agent uses the user's accounts with, answered by the
//! app at the socket. It says which window it speaks for, and shows the pass
//! the app made for that window as it started the chat.

use {
    moonframe_providers::mcp::{socket, stdio::Server},
    serde_json::{Value, json},
    std::{
        io::{BufRead, Write},
        path::Path,
    },
};

/// The server's name, as agents see it.
pub const SERVER: &str = "moonframe-accounts";

/// Serves requests from `input` until it ends, for the window `window`.
pub fn serve(
    socket: &Path,
    window: &str,
    pass: &str,
    input: impl BufRead,
    output: impl Write,
) -> std::io::Result<()> {
    let server = Server {
        name: SERVER,
        version: env!("CARGO_PKG_VERSION"),
        tools: tools(),
    };
    server.serve(input, output, |tool, args| {
        ask(socket, window, pass, tool, args)
    })
}

pub(crate) fn tools() -> Value {
    json!([
        {
            "name": "accounts",
            "description": "The services the user can connect (their mail, GitHub, GitLab, a model provider): which are signed in, whether this chat may use them, and how to call each. Look here first when they ask about their mail, pull requests or merge requests, or want a window that uses one of these.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "account_request",
            "description": "Makes one request to a service with the user's account and gives its answer. The app adds the credentials; you never see or need them, so never ask for a password or key. The first use in this chat asks the user, who may have to sign in first: it can take minutes. Anything that changes something (sending mail, merging) asks them every time and shows them the request.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "account": { "type": "string", "description": "An id from `accounts`." },
                    "method": { "type": "string", "enum": ["GET", "POST", "PUT"] },
                    "path": { "type": "string", "description": "One of the paths the service takes. A GET may add `?` and a percent-encoded query." },
                    "body": { "type": "object", "description": "The JSON to send." },
                },
                "required": ["account", "path"],
            },
        },
    ])
}

/// Asks the app at `path`, in words for the agent.
pub(crate) fn ask(
    path: &Path,
    window: &str,
    pass: &str,
    tool: &str,
    args: &Value,
) -> Result<String, String> {
    let line = json!({ "window": window, "pass": pass, "tool": tool, "args": args });
    let line = socket::ask(path, &line.to_string())
        .map_err(|_| "the app is not open, so its accounts can't be used".to_owned())?;
    let answer: Value =
        serde_json::from_str(&line).map_err(|_| "the app gave no answer".to_owned())?;
    match answer["error"].as_str() {
        Some(error) => Err(error.to_owned()),
        None => Ok(answer["ok"].to_string()),
    }
}
