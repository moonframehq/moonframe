//! `moonframe mcp boards`: a Model Context Protocol server over stdio with
//! the board tools, answered by the app at the socket. It says which window's
//! chat it speaks for, and shows the pass the app gave that chat.

use {
    crate::board::MOST_OPS,
    moonframe_providers::mcp::{socket, stdio::Server},
    serde_json::{Value, json},
    std::{
        io::{BufRead, Write},
        path::Path,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    },
};

pub(crate) const SERVER: &str = "moonframe-boards";

/// Serves requests from `input` until it ends, asking the app at `socket`.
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
    server.serve_calls(input, output, |tool, args, call| {
        ask(socket, (window, pass), call, tool, args)
    })
}

fn tools() -> Value {
    let board = json!({ "type": "string", "description": "The board's id" });
    json!([
        {
            "name": "board_list",
            "description": "Lists the user's boards: diagrams that several chats can show and change at once. `yours` are those this chat may use already.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "board_open",
            "description": "Opens a board for this chat. With `title`, makes a new, empty one. With `board`, opens one there is, and gives all of it; if another chat made it, the app asks the user first, so do that only when they want it here. Give one of the two.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "board": board,
                    "title": { "type": "string", "description": "A new board's title, a few words" },
                },
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false },
        },
        {
            "name": "board_read",
            "description": "Reads a board: its revision, and its items in order, one a line. With `since`, a revision you read, only what changed after it. `by` says who changed an item last: `you` is the user, others are chats, and `~` after a chat names a sub-agent of it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "board": board,
                    "since": { "type": "integer", "description": "A revision" },
                },
                "required": ["board"],
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "board_change",
            "description": "Changes a board, which the user sees at once. All operations are done, or none. The user and other agents change it too: `seen` is the revision you last read or were given, and what someone else changed after it is never written over; the answer then shows what is there, and nothing was done. Set only the fields you mean to change.\nA diagram's items, by `kind`, with their `fields`:\n- page { title }: a tab\n- layer { page, title, hidden? }: bottom first\n- shape { page, kind: box|pill|diamond|ellipse|text|sticky, x, y, w, h, label?, fill? (\"#c7d2fe\"), layer? }\n- link { page, from, to, label?, dashed? }, between two shapes\nPut a page first, then its shapes, then their links; one change can hold them all. A page holds about 1,000 shapes and links: put more on another.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "board": board,
                    "seen": { "type": "integer", "description": "The revision you last saw; 0 for a new board" },
                    "ops": {
                        "type": "array",
                        "maxItems": MOST_OPS,
                        "items": {
                            "type": "object",
                            "properties": {
                                "op": {
                                    "type": "string",
                                    "enum": ["put", "set", "move", "remove"],
                                    "description": "put: a new item, or a whole one in place of another. set: only the fields given, null takes one away. move: puts it right after another, in front of it. remove: links of a shape and all on a page go with it",
                                },
                                "id": { "type": "string", "description": "The item's id: letters, digits, - and _. Keep ids as they are" },
                                "kind": { "type": "string", "enum": ["page", "layer", "shape", "link"], "description": "For put" },
                                "fields": { "type": "object", "description": "For put and set" },
                                "after": { "type": "string", "description": "For put and move: the id it comes after" },
                            },
                            "required": ["op", "id"],
                        },
                    },
                },
                "required": ["board", "seen", "ops"],
            },
        },
        {
            "name": "board_undo",
            "description": "Takes back your own last change to a board, except what someone changed after it. It never takes back what the user, another chat or another agent of this chat did.",
            "inputSchema": {
                "type": "object",
                "properties": { "board": board },
                "required": ["board"],
            },
        },
    ])
}

/// A name no other change has.
pub(crate) fn fresh() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    format!("{time:x}-{:x}-{count:x}", std::process::id())
}

/// Asks the app at `path` to run `tool` for the chat of a window that shows
/// its pass, whose agents know this by the id `call`: what it says, for them.
pub(crate) fn ask(
    path: &Path,
    (window, pass): (&str, &str),
    call: Option<&str>,
    tool: &str,
    args: &Value,
) -> Result<String, String> {
    let line = json!({ "window": window, "pass": pass, "call": call, "tool": tool, "args": args });
    let line = socket::ask(path, &line.to_string())
        .map_err(|_| "the app is not open, so its boards can't be reached".to_owned())?;
    let answer: Value =
        serde_json::from_str(&line).map_err(|_| "the app gave no answer".to_owned())?;
    match answer["text"].as_str() {
        Some(text) => Ok(text.to_owned()),
        None => Err(answer["error"].as_str().unwrap_or("not done").to_owned()),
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
