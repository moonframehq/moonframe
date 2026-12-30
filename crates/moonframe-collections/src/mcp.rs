//! `moonframe mcp collections`: stdio MCP server for agents with access to a
//! collection namespace.

use {
    moonframe_providers::mcp::{socket, stdio::Server},
    serde_json::{Value, json},
    std::{
        io::{BufRead, Write},
        path::Path,
    },
};

pub(crate) const SERVER: &str = "moonframe-collections";

/// Serves MCP requests from `input` until EOF, forwarding to the app socket.
pub fn serve(
    socket_path: &Path,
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
        ask(socket_path, window, pass, tool, args)
    })
}

fn tools() -> Value {
    let ns = json!({
        "type": "string",
        "description": "Collection namespace (defaults to this chat's own namespace, or an app namespace granted to this chat)"
    });
    let string = json!({ "type": "string" });
    json!([
        {
            "name": "collection_list",
            "description": "List records in a workspace collection namespace (projects, films, cuts, beats, comments, artifacts). Filter by kind, parent, status, or text query.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "namespace": ns,
                    "kind": string,
                    "parent": string,
                    "status": string,
                    "query": string,
                    "limit": { "type": "integer", "minimum": 1, "maximum": 250 }
                }
            },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "collection_get",
            "description": "Fetch a single record by id with its full JSON data.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "namespace": ns,
                    "id": string
                }
            },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "collection_put",
            "description": "Create or replace a record in a workspace collection. Watching views update live on the next frame.",
            "inputSchema": {
                "type": "object",
                "required": ["kind", "title"],
                "properties": {
                    "namespace": ns,
                    "kind": string,
                    "id": string,
                    "parent": string,
                    "title": string,
                    "status": string,
                    "tags": { "type": "array", "items": string },
                    "data": { "type": "object" }
                }
            }
        },
        {
            "name": "collection_patch",
            "description": "Update fields on an existing record by id. Keys in `data` are shallow-merged (null deletes a key).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "namespace": ns,
                    "id": string,
                    "parent": { "type": ["string", "null"] },
                    "title": string,
                    "status": { "type": ["string", "null"] },
                    "tags": { "type": "array", "items": string },
                    "data": { "type": "object" }
                }
            }
        },
        {
            "name": "collection_delete",
            "description": "Delete a record by id from a workspace collection.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "namespace": ns,
                    "id": string
                }
            }
        }
    ])
}

fn ask(path: &Path, window: &str, pass: &str, tool: &str, args: &Value) -> Result<String, String> {
    let line = json!({
        "window": window,
        "pass": pass,
        "tool": tool,
        "args": args,
    });
    let reply = socket::ask(path, &line.to_string())
        .map_err(|_| "the app is not open, so collections cannot be reached".to_owned())?;
    let parsed: Value =
        serde_json::from_str(&reply).map_err(|_| "the app gave an unreadable answer".to_owned())?;
    match parsed["text"].as_str() {
        Some(text) => Ok(text.to_owned()),
        None => Err(parsed["error"]
            .as_str()
            .unwrap_or("request failed")
            .to_owned()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_list_names_its_items() {
        let bare = moonframe_providers::mcp::bare_lists(&super::tools());
        assert!(bare.is_empty(), "{bare:?}");
    }
}
