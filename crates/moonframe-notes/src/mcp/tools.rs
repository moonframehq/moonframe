//! What the server tells an agent: its instructions and each tool's schema.

use serde_json::{Value, json};

pub(super) const INSTRUCTIONS: &str = "A Commonplace vault: markdown notes (Obsidian's format) with an index. \
Read the vault's AGENTS.md first (read {path: \"AGENTS.md\"}). Find notes with search, query, backlinks and tasks \
instead of listing files. You own wiki/, index.md and log.md: change them with write, passing the hash read gave you. \
You may add new files to raw/ but never change one. Every other note is the person's: use propose_edit, which they accept or reject. \
Run lint to find orphan wiki pages, links to pages that don't exist, and titles several notes share.";

fn paging() -> Value {
    json!({
        "offset": { "type": "integer", "minimum": 0, "description": "Rows to skip (default 0)." },
        "limit": { "type": "integer", "minimum": 1, "maximum": super::MOST_ROWS, "description": "Most rows (default 20)." },
    })
}

fn with_paging(mut properties: Value) -> Value {
    if let (Some(into), Value::Object(paging)) = (properties.as_object_mut(), paging()) {
        into.extend(paging);
    }
    properties
}

pub(super) fn list() -> Value {
    json!([
        {
            "name": "search",
            "description": "Full-text search (BM25) over titles, aliases and text, best first. Words, \"phrases\", a trailing prefix, and filters: tag:x, type:x, path:folder/, owner:human|llm|source, -word to exclude.",
            "inputSchema": {
                "type": "object",
                "properties": with_paging(json!({ "query": { "type": "string" } })),
                "required": ["query"],
            },
        },
        {
            "name": "read",
            "description": "A note's text with its owner (whether you may write it), hash (pass it to write or propose_edit), frontmatter, tags, headings and outgoing links. `path` is a vault path or a title as a [[link]] would write it.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"],
            },
        },
        {
            "name": "backlinks",
            "description": "The notes that link to a note, with the line around each link, and the notes that mention its title without linking it.",
            "inputSchema": {
                "type": "object",
                "properties": with_paging(json!({ "path": { "type": "string" } })),
                "required": ["path"],
            },
        },
        {
            "name": "query",
            "description": "Notes by structure, newest first: every filter given must hold. `type` is the frontmatter type, `tag` matches nested tags too, `property` a frontmatter key the note has and `value` what it holds (or one item of its list). With no filter, lists the vault's types and tags with counts.",
            "inputSchema": {
                "type": "object",
                "properties": with_paging(json!({
                    "type": { "type": "string" },
                    "tag": { "type": "string" },
                    "property": { "type": "string" },
                    "value": { "type": "string" },
                    "folder": { "type": "string", "description": "Only notes under this folder, `wiki` say." },
                })),
            },
        },
        {
            "name": "tasks",
            "description": "Tasks (- [ ] lines) across the vault with their note and line, open ones only unless `done` is true.",
            "inputSchema": {
                "type": "object",
                "properties": with_paging(json!({ "done": { "type": "boolean" } })),
            },
        },
        {
            "name": "lint",
            "description": "The vault's mechanical problems: orphans (notes nothing links to, under `folder`, `wiki` by default, \"\" for all), unresolved links (to pages that don't exist yet) and ambiguous titles (several notes share one, so a bare [[link]] may pick the wrong one). Contradictions and stale claims are yours to judge.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "folder": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": super::MOST_ROWS, "description": "Most of each (default 50)." },
                },
            },
        },
        {
            "name": "write",
            "description": "Write a note you own: wiki/, index.md, log.md, or a new file in raw/. Journaled, atomic and committed to the vault's history as the assistant. A new note gets an id; for an existing one pass the `hash` read gave you: edits made since are merged. `append` adds `text` at the end instead (a log.md entry) and needs no hash. Refused where it would rewrite what the person wrote in the note.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Vault path ending in .md, such as wiki/Forgetting curve.md." },
                    "text": { "type": "string", "description": "The whole note, frontmatter included, or with `append` the text to add." },
                    "hash": { "type": "string" },
                    "append": { "type": "boolean" },
                    "message": { "type": "string", "description": "The history commit's message, such as `ingest: Make It Stick`." },
                },
                "required": ["path", "text"],
            },
        },
        {
            "name": "propose_edit",
            "description": "Propose a change to a note the person owns (notes/, journal/, inbox.md, anything outside your folders), or a new note there. The note is not touched: the person accepts or rejects the proposal. Give the whole proposed text and a short reason; pass the `hash` read gave you.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "text": { "type": "string" },
                    "reason": { "type": "string" },
                    "hash": { "type": "string" },
                    "run": { "type": "string", "description": "Groups this proposal with the others of one piece of work (letters, digits, - and _), so the person reviews them together." },
                },
                "required": ["path", "text", "reason"],
            },
        },
    ])
}
