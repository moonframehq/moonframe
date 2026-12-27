//! `moonframe mcp boards`: a Model Context Protocol server over stdio with
//! the board tools, answered by the app at the socket. It says which window's
//! chat it speaks for, and shows the pass the app gave that chat.

use {
    crate::board::MOST_OPS,
    moonframe_providers::mcp::{socket, stdio::Server},
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        io::{BufRead, Write},
        path::Path,
        sync::{
            Mutex, PoisonError,
            atomic::{AtomicU64, Ordering},
        },
        time::{SystemTime, UNIX_EPOCH},
    },
};

pub(crate) const SERVER: &str = "moonframe-boards";

/// Serialize completion with cancellation and reuse of the same request id.
/// Never hold this lock while a tool runs or waits for the user.
struct Replies<W> {
    output: W,
    pending: BTreeMap<String, String>,
}

impl<W: Write> Replies<W> {
    fn write(&mut self, answer: Option<Value>) -> std::io::Result<()> {
        if let Some(answer) = answer {
            writeln!(self.output, "{answer}")?;
            self.output.flush()?;
        }
        Ok(())
    }

    fn finish(&mut self, id: &str, token: &str, answer: Option<Value>) -> std::io::Result<()> {
        if self.pending.get(id).is_some_and(|current| current == token) {
            self.pending.remove(id);
            self.write(answer)?;
        }
        Ok(())
    }
}

/// Serves requests from `input` until it ends, asking the app at `socket`.
pub fn serve(
    socket: &Path,
    window: &str,
    pass: &str,
    input: impl BufRead,
    output: impl Write + Send,
) -> std::io::Result<()> {
    let server = Server {
        name: SERVER,
        version: env!("CARGO_PKG_VERSION"),
        tools: tools(),
    };
    let replies = Mutex::new(Replies {
        output,
        pending: BTreeMap::new(),
    });
    let replies = || replies.lock().unwrap_or_else(PoisonError::into_inner);
    let cancel = |token: String| {
        let _ = request(
            socket,
            (window, pass),
            None,
            "cancel",
            &Value::Null,
            Some(&token),
        );
    };
    let answer = |line: &str, token: Option<&str>| {
        server.answer(line, &|tool, args, call| {
            request(socket, (window, pass), call, tool, args, token)
        })
    };
    std::thread::scope(|scope| {
        let result = (|| {
            for line in input.lines() {
                let line = line?;
                let msg: Value = serde_json::from_str(&line).unwrap_or_default();
                if msg["method"] == "notifications/cancelled" {
                    let token = replies()
                        .pending
                        .remove(&msg["params"]["requestId"].to_string());
                    if let Some(token) = token {
                        cancel(token)
                    }
                    continue;
                }
                let p = &msg["params"];
                if msg["method"] != "tools/call"
                    || msg.get("id").is_none()
                    || p["name"] != "progress_report"
                    || !p["arguments"]["question"].is_string()
                {
                    let result = answer(&line, None);
                    replies().write(result)?;
                    continue;
                }
                let id = msg["id"].to_string();
                let token = fresh();
                {
                    let mut active = replies();
                    if active.pending.len() >= 32 || active.pending.contains_key(&id) {
                        active.write(Some(
                            json!({"id":msg["id"],"jsonrpc":"2.0","error":{"code":-32600,"message":"duplicate or too many waiting calls"}}),
                        ))?;
                        continue;
                    }
                    active.pending.insert(id.clone(), token.clone());
                }
                let answer = &answer;
                std::thread::Builder::new()
                    .name("boards-wait".into())
                    .spawn_scoped(scope, move || {
                        let result = answer(&line, Some(&token));
                        let _ = replies().finish(&id, &token, result);
                    })?;
            }
            Ok(())
        })();
        let remaining = std::mem::take(&mut replies().pending);
        for token in remaining.into_values() {
            cancel(token)
        }
        result
    })
}

fn tools() -> Value {
    let board = json!({ "type": "string", "description": "The board's id" });
    let string = json!({"type":"string"});
    let steps = json!({"type":"array","items":{"type":"object","required":["id","text"],"properties":{"id":string,"text":string}}});
    json!([
        {
            "name":"progress_open",
            "description":"Start this chat's progress board before delegating parallel jobs. Returns the board id. Use short unique ids per job and per step within its job. Replaces the current board.",
            "inputSchema":{"type":"object","required":["title","jobs"],"properties":{"title":string,"jobs":{"type":"array","maxItems":12,"items":{"type":"object","required":["id","title","steps"],"properties":{"id":string,"title":string,"steps":steps}}}}}
        },
        {
            "name":"progress_report",
            "description":"Report your job. Use now when starting a step, said when done. Only the identified main agent can verify a said step with checked. A question with 2-4 short choices waits up to two minutes. If unanswered, stop and return the question to the main agent.",
            "inputSchema":{"type":"object","required":["board","job"],"properties":{"board":board,"job":string,"line":string,"step":string,"state":{"type":"string","enum":["now","said","checked"]},"add_steps":steps,"question":string,"choices":{"type":"array","items":string}}}
        },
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
            "description": "Reads a board: its revision, and its items in order, one a line. With `since`, a revision you read, only what changed after it. The threads about its shapes come last. `by` says who changed an item last: `you` is the user, others are chats, and `~` after a chat names a sub-agent of it.",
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
            "name": "board_note",
            "description": "Says something about shapes of a board, in a thread the user sees pinned to them and every agent on the board reads. Use one when what another agent drew clashes with yours, when a fact is missing, or for a question; not for approval, nor to tell what you did. Whoever drew a shape changes it; the others ask here.\n- With `about`, `title` and `text`: begins a thread.\n- With `thread` and `text`: replies. You have two replies; then leave it to the user.\n- With `thread`, `text` and `choices`: asks the user, who picks one or writes. Nobody else can say more until they do.\n- With `thread`, `text` and `settle`: ends it. Say what was changed, once it is.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "board": board,
                    "about": { "type": "array", "items": { "type": "string" }, "description": "To begin one: the ids of 1 to 8 shapes on one page" },
                    "title": { "type": "string", "description": "To begin one: a few words" },
                    "thread": { "type": "integer", "description": "The number of one there is" },
                    "text": { "type": "string", "description": "One or two short sentences, plain words" },
                    "choices": { "type": "array", "items": { "type": "string" }, "description": "2 to 4 answers for the user, a few words each" },
                    "settle": { "type": "boolean" },
                },
                "required": ["board", "text"],
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false },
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
#[cfg(all(test, unix))]
pub(crate) fn ask(
    path: &Path,
    (window, pass): (&str, &str),
    call: Option<&str>,
    tool: &str,
    args: &Value,
) -> Result<String, String> {
    request(path, (window, pass), call, tool, args, None)
}

fn request(
    path: &Path,
    (window, pass): (&str, &str),
    call: Option<&str>,
    tool: &str,
    args: &Value,
    token: Option<&str>,
) -> Result<String, String> {
    let line = json!({ "token": token,"window": window, "pass": pass, "call": call, "tool": tool, "args": args });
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
    use {
        crate::mcp::{Replies, tools},
        serde_json::json,
    };

    #[test]
    fn a_cancelled_worker_cannot_complete_a_reused_id() -> std::io::Result<()> {
        // Cancellation removed the old token. A second request now owns id 3.
        let mut replies = Replies {
            output: Vec::new(),
            pending: [("3".to_owned(), "new".to_owned())].into(),
        };
        replies.finish("3", "old", Some(json!({"id":3,"error":"cancelled"})))?;
        assert!(replies.output.is_empty());
        assert_eq!(replies.pending.get("3").map(String::as_str), Some("new"));
        let answer = json!({"id":3,"result":"Yes"});
        replies.finish("3", "new", Some(answer.clone()))?;
        assert_eq!(replies.output, format!("{answer}\n").as_bytes());
        assert!(replies.pending.is_empty());
        Ok(())
    }

    #[test]
    fn every_list_names_its_items() {
        let bare = moonframe_providers::mcp::bare_lists(&tools());
        assert!(bare.is_empty(), "{bare:?}");
    }
}
