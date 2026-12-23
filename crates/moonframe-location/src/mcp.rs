//! `moonframe mcp location`: a Model Context Protocol server over stdio
//! with one tool, `user_location`, answered by the app at the socket.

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
        name: "moonframe-location",
        version: env!("CARGO_PKG_VERSION"),
        tools: json!([{
            "name": "user_location",
            "description": "Where the user is now: latitude, longitude, and how far off it may be. Call it when where they are changes what you show or say (a trip from here, places nearby, the weather), not otherwise. The first time, macOS asks the user; they may take a while, or say no.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        }]),
    };
    server.serve(input, output, |_, _| ask(socket))
}

/// Asks the app at `path` for one position, in words for the agent.
pub(crate) fn ask(path: &Path) -> Result<String, String> {
    let line = socket::ask(path, "where")
        .map_err(|_| "the app is not open, so it can't say where the user is".to_owned())?;
    let answer: Value =
        serde_json::from_str(&line).map_err(|_| "the app gave no answer".to_owned())?;
    match (answer["lat"].as_f64(), answer["lon"].as_f64()) {
        (Some(lat), Some(lon)) => Ok(format!(
            "The user is at {lat}, {lon} (within {:.0} m).",
            answer["meters"].as_f64().unwrap_or_default()
        )),
        _ => Err(answer["error"].as_str().unwrap_or("not found").to_owned()),
    }
}
