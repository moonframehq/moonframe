//! Live blocks: a ` ```commonplace ` fence in a note runs as a `ui.luau`
//! component, and this is its read-only view of the vault
//! (plans/commonplace.md 7.3).
//!
//! The component asks its host for what it shows; the host passes it on as
//! `{ live = { block, note?, watch = { <name> = query } } }`, which replaces
//! that block's queries (an empty `watch` stops them). Each is answered
//! `{ live = block, view = name, data }` now and again whenever its answer
//! changes, run on this provider's thread like every view. A query is one of:
//!
//! - `{ kind = "query", type?, tag?, property?, value?, folder? }`: notes by
//!   structure, every filter given holding, newest change first, each row
//!   `{ path, title, excerpt, mtime, words, props }`;
//! - `{ kind = "tasks", done? }`: `- [ ]` lines across the vault;
//! - `{ kind = "backlinks", path? }`: what links to `path`, the block's own
//!   note when left out;
//! - `{ kind = "types" }` and `{ kind = "tags" }`: counts.
//!
//! Every answer is a page of at most [`MAX_ROWS`] rows (`limit`, `offset`)
//! of the index's data: no file's text, no path outside the vault. A block
//! keeps at most [`MAX_QUERIES`] queries, and one host [`MAX_BLOCKS`]
//! blocks, the one asked of longest ago forgotten first.
//!
//! What a block may run is decided here too ([`trust`]): the `note` view
//! lists in `live` the hashes of its fences that run without asking.

#[cfg(test)]
mod page;
#[cfg(test)]
mod tests;
mod trust;

use {
    super::actions::VaultOps,
    crate::{Error, Filter, Index},
    moonframe_providers::Handle,
    serde_json::{Map, Value, json},
    std::collections::BTreeMap,
    trust::Trust,
};

/// Blocks one host keeps live at once.
const MAX_BLOCKS: usize = 32;
/// Queries one block may keep.
const MAX_QUERIES: usize = 8;
/// Rows one answer holds at most.
const MAX_ROWS: usize = 100;
/// Properties a `query` row carries, and the longest text of each.
const MAX_PROPS: usize = 24;
const MAX_PROP_TEXT: usize = 400;
/// Longest block id or query name.
const MAX_NAME: usize = 64;

/// One block's queries and what each last answered.
struct Block {
    note: String,
    queries: BTreeMap<String, Value>,
    sent: BTreeMap<String, String>,
    used: u64,
}

/// Every host's live blocks, by host and block id.
#[derive(Default)]
pub(super) struct Live {
    blocks: BTreeMap<(String, String), Block>,
    asked: u64,
    /// Which blocks run (see `trust`).
    trust: Trust,
}

/// An answer to send: to whom, and the message.
pub(super) type Answer = (String, Value);

impl Live {
    /// Takes `{ block, note?, watch }` from `owner`; the key of the block to
    /// answer now, or why it was refused.
    pub(super) fn watch(
        &mut self,
        owner: &str,
        message: &Value,
    ) -> Result<(String, String), String> {
        let block = message
            .get("block")
            .and_then(Value::as_str)
            .filter(|block| !block.is_empty() && block.len() <= MAX_NAME)
            .ok_or("a live block needs a `block` id")?
            .to_string();
        let note = message
            .get("note")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let queries: BTreeMap<String, Value> = match message.get("watch") {
            None | Some(Value::Null) => BTreeMap::new(),
            Some(Value::Object(watch)) => watch
                .iter()
                .filter(|(name, _)| name.len() <= MAX_NAME)
                .map(|(name, query)| (name.clone(), query.clone()))
                .collect(),
            Some(_) => return Err("`watch` is a table of named queries".to_string()),
        };
        if queries.len() > MAX_QUERIES {
            return Err(format!("a live block keeps at most {MAX_QUERIES} queries"));
        }
        let key = (owner.to_string(), block);
        // A page (a component a mod drew) shows one note: its blocks for any
        // other one are gone. A mod's own blocks (chat's widgets) are not
        // a page's, and each keeps the note it was asked from.
        if is_page(owner) {
            self.blocks
                .retain(|(host, _), kept| host != owner || kept.note == note);
        }
        if queries.is_empty() {
            self.blocks.remove(&key);
            return Ok(key);
        }
        self.asked += 1;
        let mine = self.blocks.keys().filter(|(host, _)| host == owner).count();
        if !self.blocks.contains_key(&key) && mine >= MAX_BLOCKS {
            let oldest = self
                .blocks
                .iter()
                .filter(|((host, _), _)| host == owner)
                .min_by_key(|(_, block)| block.used)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                self.blocks.remove(&oldest);
            }
        }
        // The same queries asked again (the block loaded again): answered again.
        self.blocks.insert(key.clone(), Block {
            note,
            queries,
            sent: BTreeMap::new(),
            used: self.asked,
        });
        Ok(key)
    }

    /// The mod `host` shows `note` now (none: no note): the blocks its
    /// pages drew for any other note stop, so nothing hidden is answered.
    pub(super) fn follow(&mut self, host: &str, note: Option<&str>) {
        self.blocks.retain(|(owner, _), block| {
            let drawn_by = owner.split('/').next().unwrap_or(owner);
            !(is_page(owner) && drawn_by == host && note != Some(block.note.as_str()))
        });
    }

    /// Runs the blocks' queries (`only` that block's) and gives the answers
    /// that changed since they were last sent.
    pub(super) fn refresh(
        &mut self,
        index: &Index,
        only: Option<&(String, String)>,
    ) -> Vec<Answer> {
        let mut answers = Vec::new();
        for ((owner, id), block) in &mut self.blocks {
            if only.is_some_and(|only| only.0 != *owner || only.1 != *id) {
                continue;
            }
            for (name, query) in &block.queries {
                let data = run(index, &block.note, query)
                    .unwrap_or_else(|problem| json!({ "error": problem.to_string() }));
                let print = super::views::fingerprint(&data);
                if block.sent.get(name) == Some(&print) {
                    continue;
                }
                block.sent.insert(name.clone(), print);
                answers.push((
                    owner.clone(),
                    json!({ "live": id, "view": name, "data": data }),
                ));
            }
        }
        answers
    }

    /// Forgets what was sent, so every block is answered afresh (another
    /// vault was opened).
    pub(super) fn reset(&mut self) {
        for block in self.blocks.values_mut() {
            block.sent.clear();
        }
    }

    /// Another vault was opened, its index at `index`: its approvals are
    /// kept beside it, and every block is answered afresh.
    pub(super) fn open(&mut self, index: &std::path::Path) {
        self.trust = Trust::open(index);
        self.reset();
    }

    /// Sends what changed after the vault did (`all`: not when one view
    /// alone was asked for).
    pub(super) fn send_changes(&mut self, host: &Handle, index: &Index, all: bool) {
        if all {
            for (to, message) in self.refresh(index, None) {
                super::send(host, &to, message);
            }
        }
    }
}

/// Whether `owner` is a component a mod drew (`mod/component#id`), not
/// the mod itself.
fn is_page(owner: &str) -> bool {
    owner.contains('/')
}

fn text<'a>(query: &'a Value, key: &str) -> Option<&'a str> {
    query
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn count(query: &Value, key: &str, default: usize) -> usize {
    query
        .get(key)
        .and_then(Value::as_u64)
        .map_or(default, |value| {
            usize::try_from(value).unwrap_or(usize::MAX)
        })
}

/// The answer to one block query now. `note` is the block's own note.
pub(super) fn run(index: &Index, note: &str, query: &Value) -> Result<Value, Error> {
    let offset = count(query, "offset", 0);
    let limit = count(query, "limit", 50).clamp(1, MAX_ROWS);
    let kind = text(query, "kind").unwrap_or("");
    Ok(match kind {
        "query" => {
            let filter = Filter {
                kind: text(query, "type").map(str::to_string),
                tag: text(query, "tag").map(str::to_string),
                property: text(query, "property").map(str::to_string),
                value: text(query, "value").map(str::to_string),
                folder: text(query, "folder").map(str::to_string),
            };
            if filter.is_empty() {
                return Err(Error::Invalid(
                    "a query needs a type, tag, property or folder".to_string(),
                ));
            }
            let mut rows = Vec::new();
            for listed in index.query(&filter, offset, limit)? {
                let props = index
                    .info(&listed.path)?
                    .map(|info| bounded_props(&info.props))
                    .unwrap_or_default();
                rows.push(json!({
                    "path": listed.path,
                    "title": listed.title,
                    "excerpt": listed.excerpt,
                    "mtime": listed.mtime,
                    "words": listed.words,
                    "props": props,
                }));
            }
            json!({ "rows": rows, "offset": offset })
        },
        "tasks" => {
            let done = query.get("done").and_then(Value::as_bool).unwrap_or(false);
            json!({ "rows": index.tasks(done, offset, limit)?, "offset": offset })
        },
        "backlinks" => {
            let path = text(query, "path").unwrap_or(note);
            json!({ "path": path, "rows": index.backlinks(path, offset, limit)?, "offset": offset })
        },
        "types" => {
            let rows: Vec<_> = index
                .types(false)?
                .into_iter()
                .skip(offset)
                .take(limit)
                .collect();
            json!({ "rows": rows, "offset": offset })
        },
        "tags" => {
            let rows: Vec<_> = index.tags()?.into_iter().skip(offset).take(limit).collect();
            json!({ "rows": rows, "offset": offset })
        },
        other => {
            return Err(Error::Invalid(format!(
                "no live query of kind {other:?} (query, tasks, backlinks, types, tags)"
            )));
        },
    })
}

/// A note's properties as a block sees them: at most [`MAX_PROPS`], each
/// text cut to [`MAX_PROP_TEXT`] bytes.
fn bounded_props(props: &Value) -> Value {
    let Some(props) = props.as_object() else {
        return json!({});
    };
    let mut out = Map::new();
    for (key, value) in props.iter().take(MAX_PROPS) {
        out.insert(key.clone(), bounded(value));
    }
    Value::Object(out)
}

fn bounded(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(crate::text::clip(text, MAX_PROP_TEXT)),
        Value::Array(items) => Value::Array(items.iter().take(MAX_PROPS).map(bounded).collect()),
        Value::Object(_) => Value::String(crate::text::clip(&value.to_string(), MAX_PROP_TEXT)),
        other => other.clone(),
    }
}

/// The starter vault's stock live blocks, and two books for their table.
pub(super) const STARTER: &[(&str, &str)] = &[
    (
        "notes/Live blocks.md",
        include_str!("starter/Live blocks.md"),
    ),
    ("notes/Piranesi.md", include_str!("starter/Piranesi.md")),
    (
        "notes/The Left Hand of Darkness.md",
        include_str!("starter/The Left Hand of Darkness.md"),
    ),
];

/// The changes a live block asks for that only it needs (`task`); every
/// other message is not the provider's.
pub(super) fn act(vault: &mut impl VaultOps, message: &Value, stamp: &str) -> Result<Value, Error> {
    match message.get("task") {
        Some(task) => check_task(vault, task, stamp),
        None => Err(Error::Invalid(format!(
            "not something the notes provider does: {message}"
        ))),
    }
}

/// `task = { path, line, done, text? }`: ticks (or unticks) the task on
/// `line` (from 1) of `path`. `text`, when given, must still be the task's
/// text there, so a line that moved is not the one changed.
fn check_task(vault: &mut impl VaultOps, task: &Value, stamp: &str) -> Result<Value, Error> {
    let path = text(task, "path").unwrap_or("");
    let line = count(task, "line", 0);
    let done = task.get("done").and_then(Value::as_bool).unwrap_or(true);
    let current = vault.read(path)?;
    let mut lines: Vec<&str> = current.split_inclusive('\n').collect();
    let Some(at) = line.checked_sub(1).filter(|at| *at < lines.len()) else {
        return Err(Error::Invalid(format!("{path} has no line {line}")));
    };
    let old = lines[at];
    let Some((before, rest)) = task_marker(old) else {
        return Err(Error::Invalid(format!(
            "line {line} of {path} is not a task"
        )));
    };
    if let Some(expected) = text(task, "text")
        // The index keeps a task's text clipped: compared as it keeps it.
        && crate::text::clip(rest.trim(), crate::parse::CONTEXT) != expected.trim()
    {
        return Err(Error::Invalid(format!(
            "the task on line {line} of {path} changed; look again"
        )));
    }
    let new = format!(
        "{before}[{}]{rest}",
        if done {
            "x"
        } else {
            " "
        }
    );
    lines[at] = &new;
    let updated: String = lines.concat();
    let saved = vault.write(path, &updated, Some(&current), stamp)?;
    Ok(
        json!({ "action": "task", "ok": true, "path": path, "line": line, "done": done, "saved": saved }),
    )
}

/// A task line split around its box: `- ` (indent and bullet) and the text
/// after `[ ]`.
fn task_marker(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    let bullet = ["- ", "* ", "+ "]
        .iter()
        .find(|bullet| trimmed.starts_with(**bullet))
        .map(|bullet| bullet.len())
        .or_else(|| {
            let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
            let after = trimmed.get(digits..)?;
            (digits > 0 && (after.starts_with(". ") || after.starts_with(") ")))
                .then_some(digits + 2)
        })?;
    let start = indent + bullet;
    let boxed = line.get(start..start + 3)?;
    matches!(boxed, "[ ]" | "[x]" | "[X]").then(|| (&line[..start], &line[start + 3..]))
}

/// Adds to a `note` view's answer (`kind` is the view's) `live`: the hashes
/// of its blocks that run without asking, when it has any.
pub(super) fn annotate(
    live: &mut Live,
    vault: &super::VaultSession,
    kind: &str,
    answer: &mut Value,
) {
    if kind != "note" {
        return;
    }
    let trust = &mut live.trust;
    let (Some(path), Some(text)) = (
        answer.get("path").and_then(Value::as_str),
        answer.get("text").and_then(Value::as_str),
    ) else {
        return;
    };
    let runs = trust.runs(
        #[cfg(feature = "history")]
        vault.history(),
        path,
        text,
    );
    #[cfg(not(feature = "history"))]
    let _ = vault;
    if !runs.is_empty()
        && let Some(object) = answer.as_object_mut()
    {
        object.insert("live".to_string(), json!(runs));
    }
}

impl super::Provider {
    /// Live blocks' messages, from anyone: `live` (a block's queries) and
    /// `live_approve = hash` (Run pressed on a block, from a person's
    /// editor or a component it drew); every other message as before.
    pub(super) fn receive_live_first(&mut self, host: &Handle, from: &str, message: Value) {
        if !self.live_receive(host, from, &message) {
            self.receive_inner(host, from, message);
        }
    }

    /// A mod's `note` view moved to another note or stopped: its pages'
    /// blocks for the note it left stop too.
    fn note_shown(&mut self, from: &str, message: &Value) {
        if message.get("unwatch").and_then(Value::as_str) == Some("note") {
            self.live.follow(from, None);
        } else if let Some(watch) = message.get("watch")
            && watch.get("id").and_then(Value::as_str) == Some("note")
            && watch.get("kind").and_then(Value::as_str) == Some("note")
        {
            self.live
                .follow(from, watch.get("path").and_then(Value::as_str));
        }
    }

    /// A save (or create) from the person's editor: the blocks it adds are
    /// ones they typed (in the text the editor sent, measured against the
    /// text it started from, or the note on disk when it gives none).
    fn note_typed(&mut self, from: &str, message: &Value) {
        // A note the editor creates with text in it starts from nothing.
        let Some(save) = message.get("save").or_else(|| message.get("create")) else {
            return;
        };
        let created = message.get("save").is_none();
        let Some(text) = save.get("text").and_then(Value::as_str) else {
            return;
        };
        if self.automated(from) || !text.contains("```commonplace") {
            return;
        }
        let base = match save.get("base").and_then(Value::as_str) {
            Some(base) => base.to_string(),
            None if created => String::new(),
            None => save
                .get("path")
                .and_then(Value::as_str)
                .and_then(|path| self.vault.as_ref()?.read(path).ok())
                .unwrap_or_default(),
        };
        if let Err(problem) = self.live.trust.typed(text, &base) {
            tracing::warn!(%problem, "live blocks: could not keep typed blocks");
        }
    }

    fn live_receive(&mut self, host: &Handle, from: &str, message: &Value) -> bool {
        self.note_shown(from, message);
        if let Some(watch) = message.get("live") {
            match self.live.watch(from, watch) {
                Ok(key) => {
                    if let Some(index) = self.vault.as_ref().and_then(|vault| vault.reader()) {
                        for (to, answer) in self.live.refresh(index, Some(&key)) {
                            super::send(host, &to, answer);
                        }
                    }
                },
                Err(problem) => super::send(
                    host,
                    from,
                    json!({ "live": watch.get("block"), "error": problem }),
                ),
            }
            return true;
        }
        let Some(hash) = message.get("live_approve") else {
            self.note_typed(from, message);
            return false;
        };
        // A component's key starts with the mod that drew it.
        let drawn_by = from.split('/').next().unwrap_or(from);
        let approved = if self.automated(drawn_by) {
            Err("only [settings] editors may approve a live block".to_string())
        } else {
            trust::hash_of(hash)
                .ok_or_else(|| "not a block's hash".to_string())
                .and_then(|hash| {
                    self.live
                        .trust
                        .approve(hash)
                        .map_err(|problem| problem.to_string())
                })
        };
        match approved {
            Ok(true) => self.changed(host),
            Ok(false) => {},
            Err(problem) => super::send(
                host,
                from,
                json!({ "action": "live_approve", "ok": false, "error": problem }),
            ),
        }
        true
    }
}
