//! `commonplace mcp`: the notes engine as a Model Context Protocol server
//! over stdio (JSON-RPC 2.0, one message a line), so an agent outside the
//! app (Claude Code, Codex) asks the vault's index instead of grepping it
//! and writes through the engine instead of around it.
//!
//! Reads: `search`, `read`, `backlinks`, `query`, `tasks`, `lint`. Writes:
//! `write`, only to the agent's own paths (`wiki/`, `index.md`, `log.md`,
//! new files in `raw/`), journaled and committed as the assistant, and
//! refused where they would rewrite what a person wrote; `propose_edit`
//! for everything else, which never touches the note (VAULT.md, section 3).

// keep-sorted start
mod tools;
mod write;
// keep-sorted end

use {
    crate::{Error, Vault},
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        io::{BufRead, Write},
        path::Path,
    },
};

/// The protocol version answered when the client asks for none.
const PROTOCOL: &str = "2025-06-18";
/// The longest line read: a note at the engine's size limit, escaped.
const MOST_LINE: usize = 16 << 20;
/// Most rows one call returns, whatever `limit` asks.
const MOST_ROWS: usize = 200;
/// Notes whose served text is remembered, to merge a write made from it.
const REMEMBERED: usize = 256;

/// The server: one vault, and the text of the notes it served lately.
pub struct Server {
    vault: Vault,
    /// The text last served or written for a path: the base a later
    /// `write` naming its hash merges from.
    served: HashMap<String, String>,
}

impl Server {
    /// Opens the vault at `root`. Each tool call brings its index up to date.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, Error> {
        Ok(Self::new(Vault::open(root)?))
    }

    /// Serves `vault`.
    pub fn new(vault: Vault) -> Self {
        Self {
            vault,
            served: HashMap::new(),
        }
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    /// Serves requests from `input` until it ends.
    pub fn serve(
        &mut self,
        mut input: impl BufRead,
        mut output: impl Write,
    ) -> std::io::Result<()> {
        use std::io::Read as _;
        let mut raw = Vec::new();
        loop {
            raw.clear();
            let read = input
                .by_ref()
                .take((MOST_LINE + 2) as u64)
                .read_until(b'\n', &mut raw)?;
            if read == 0 {
                break;
            }
            let answer = if raw.len() > MOST_LINE && !raw.ends_with(b"\n") {
                // Drain the rest of the oversized line without keeping it.
                let mut discard = Vec::new();
                loop {
                    discard.clear();
                    let n = input.by_ref().take(8192).read_until(b'\n', &mut discard)?;
                    if n == 0 || discard.ends_with(b"\n") {
                        break;
                    }
                }
                Some(error(Value::Null, -32600, "request too large"))
            } else {
                match std::str::from_utf8(&raw) {
                    Ok(line) if line.trim().is_empty() => None,
                    Ok(line) => self.answer(line.trim_end_matches(['\r', '\n'])),
                    Err(e) => Some(error(Value::Null, -32700, &e.to_string())),
                }
            };
            if let Some(answer) = answer {
                writeln!(output, "{answer}")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// The answer to one line, `None` for a notification.
    pub fn answer(&mut self, line: &str) -> Option<Value> {
        let request: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => return Some(error(Value::Null, -32700, &e.to_string())),
        };
        let id = request.get("id").cloned()?;
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => {
                let version = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or(PROTOCOL);
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "commonplace", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": tools::INSTRUCTIONS,
                })
            },
            "ping" => json!({}),
            "tools/list" => json!({ "tools": tools::list() }),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
                match self.call(name, &arguments) {
                    Ok(value) => {
                        let text = serde_json::to_string_pretty(&value).unwrap_or_default();
                        json!({ "content": [{ "type": "text", "text": text }] })
                    },
                    Err(text) => {
                        json!({ "content": [{ "type": "text", "text": text }], "isError": true })
                    },
                }
            },
            other => return Some(error(id, -32601, &format!("no method `{other}`"))),
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }

    /// One tool call, on an index brought up to date with the files first:
    /// the person, the app and other agents change them meanwhile.
    fn call(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        self.vault.scan().map_err(|e| e.to_string())?;
        let args = Args(args);
        let (offset, limit) = (
            args.count("offset", 0),
            args.count("limit", 20).min(MOST_ROWS),
        );
        let index = self.vault.index();
        match tool {
            "search" => rows(index.search(args.text("query")?, offset, limit)),
            "read" => self.read(args.text("path")?),
            "backlinks" => {
                let path = self.locate(args.text("path")?)?;
                let index = self.vault.index();
                Ok(json!({
                    "path": path,
                    "backlinks": rows(index.backlinks(&path, offset, limit))?,
                    "unlinked_mentions": rows(index.mentions(&path, limit))?,
                }))
            },
            "query" => {
                let filter = crate::Filter {
                    kind: args.optional("type"),
                    tag: args.optional("tag"),
                    property: args.optional("property"),
                    value: args.optional("value"),
                    folder: args.optional("folder"),
                };
                if filter.is_empty() {
                    return Ok(json!({
                        "types": rows(index.types(false))?,
                        "tags": rows(index.tags())?,
                    }));
                }
                rows(index.query(&filter, offset, limit))
            },
            "tasks" => rows(index.tasks(args.flag("done"), offset, limit)),
            "lint" => {
                // "" is the whole vault; no folder at all, the wiki.
                let folder = args
                    .0
                    .get("folder")
                    .and_then(Value::as_str)
                    .unwrap_or("wiki");
                let limit = args.count("limit", 50).min(MOST_ROWS);
                Ok(json!({
                    "orphans": rows(index.orphans(folder.trim().trim_end_matches('/'), limit))?,
                    "unresolved": rows(index.unresolved(limit))?,
                    "ambiguous": rows(index.ambiguous(limit))?,
                }))
            },
            "write" => self.write(&args),
            "propose_edit" => self.propose(&args),
            other => Err(format!("no tool `{other}`")),
        }
    }

    /// The note `target` names: a path in the vault, or a title or alias
    /// as a `[[link]]` would write it.
    fn locate(&self, target: &str) -> Result<String, String> {
        let index = self.vault.index();
        let target = target
            .trim()
            .trim_start_matches("[[")
            .trim_end_matches("]]");
        if index.info(target).map_err(|e| e.to_string())?.is_some() {
            return Ok(target.to_string());
        }
        index
            .resolve_path(target, "")
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no note {target:?}: search for it, or give its path"))
    }

    fn read(&mut self, target: &str) -> Result<Value, String> {
        let path = self.locate(target)?;
        let text = self.vault.read(&path).map_err(|e| e.to_string())?;
        let index = self.vault.index();
        let info = index.info(&path).map_err(|e| e.to_string())?;
        let outgoing = index.outgoing(&path).map_err(|e| e.to_string())?;
        let hash = crate::digest(&text);
        let owner = crate::parse(&path, &text).owner;
        self.remember(&path, &text);
        Ok(json!({
            "path": path,
            "owner": owner,
            "may_write": write::may_write(owner, true),
            "hash": hash,
            "info": info,
            "outgoing": outgoing,
            "text": text,
        }))
    }

    /// Keeps `text` as what the agent last saw of `path`.
    fn remember(&mut self, path: &str, text: &str) {
        if self.served.len() >= REMEMBERED && !self.served.contains_key(path) {
            self.served.clear();
        }
        self.served.insert(path.to_string(), text.to_string());
    }
}

/// A tool call's arguments.
struct Args<'a>(&'a Value);

impl Args<'_> {
    fn text(&self, key: &str) -> Result<&str, String> {
        self.0
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("`{key}` is needed"))
    }

    fn optional(&self, key: &str) -> Option<String> {
        self.0
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    }

    fn count(&self, key: &str, default: usize) -> usize {
        self.0
            .get(key)
            .and_then(Value::as_u64)
            .map_or(default, |n| usize::try_from(n).unwrap_or(usize::MAX))
    }

    fn flag(&self, key: &str) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or(false)
    }
}

/// A query's rows as JSON, or its error as the tool's.
fn rows(result: Result<impl serde::Serialize, Error>) -> Result<Value, String> {
    serde_json::to_value(result.map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}
