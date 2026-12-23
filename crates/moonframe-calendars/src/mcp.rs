//! `moonframe mcp calendars`: a Model Context Protocol server over stdio,
//! whose tools the app at the socket answers.

use {
    moonframe_providers::mcp::{socket, stdio::Server},
    serde_json::{Value, json},
    std::{
        io::{BufRead, Write},
        path::Path,
    },
};

/// Serves requests from `input` until it ends, asking the app at `socket`.
pub fn serve(socket: &Path, input: impl BufRead, output: impl Write) -> std::io::Result<()> {
    let server = Server {
        name: "moonframe-calendars",
        version: env!("CARGO_PKG_VERSION"),
        tools: tools(),
    };
    server.serve(input, output, |tool, args| ask(socket, tool, args))
}

fn tools() -> Value {
    json!([
        {
            "name": "calendar_events",
            "description": "The user's own events, from the calendars on this Mac (iCloud, Google, Exchange, whichever they have there), and what time it is now. Call it when what they ask depends on their schedule. The first time, the app and then macOS ask the user; they may take a while, or say no. Read-only: it can't add or change an event.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "from": { "type": "string", "description": "The first day, YYYY-MM-DD; today when left out" },
                    "days": { "type": "integer", "description": "How many days, 1 to 92; 7 when left out" },
                    "words": { "type": "string", "description": "Only events with all these words in their title, place, people or calendar" },
                },
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "calendar_stop_sharing",
            "description": "Stops every window and agent of this app from reading the user's calendars, until the user allows them again. Call it when they ask for that.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
        },
    ])
}

/// Asks the app at `path`, in words for the agent.
pub(crate) fn ask(path: &Path, tool: &str, args: &Value) -> Result<String, String> {
    let args = if args.is_null() {
        json!({})
    } else {
        args.clone()
    };
    let line = json!({ "tool": tool, "args": args }).to_string();
    let told = socket::ask(path, &line)
        .map_err(|_| "the app is not open, so its calendars can't be read".to_owned())?;
    let told: Value =
        serde_json::from_str(&told).map_err(|_| "the app gave no answer".to_owned())?;
    match (told["text"].as_str(), told["error"].as_str()) {
        (Some(text), _) => Ok(text.to_owned()),
        (_, error) => Err(error.unwrap_or("the app gave no answer").to_owned()),
    }
}
