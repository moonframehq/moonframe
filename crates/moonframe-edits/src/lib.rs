//! The `edit` native provider: one edit document (moonframe-edit) kept
//! with its undo, changed only by operations, so a user's drag in
//! `ui.tracks`, a mod's button and an agent's tool call all go through the
//! same path and undo the same way. Shared as `app.edit`:
//!
//! - `document`: the edit, as `ui.tracks` takes it; for an edit too big to
//!   publish as a table (thousands of clips), nil, and `document_json`
//!   holds it as JSON text, which `ui.tracks` takes as well (a selection
//!   too big for the budget likewise goes as `selected_json`)
//! - `revision`: bumped by every change, undo and redo
//! - `path`, `dirty` (changed since it was last saved or opened)
//! - `can_undo`, `can_redo`, `undo_label`, `redo_label`
//! - `history`: the last steps, `{ label, by }`, oldest first
//! - `duration`: where the last clip ends
//! - `error`: why the last request failed, and `error_seq`, bumped with
//!   each, so a mod shows each once
//! - `playhead`, `selected`: where the user is and the clips chosen, shared
//!   so every mod (and an agent) sees the same
//!
//! Messages, only from mods in `[settings] editors`; one naming a file to
//! open or save, only from mods in `[settings] files` (give it paths the
//! user picked):
//! - `{ apply = op or { ops }, label?, by? }` applies operations as one
//!   step, all or none (`by` defaults to "you")
//! - `{ undo = true }`, `{ redo = true }`
//! - `{ seek = t }`, `{ select = ids }`: not edits, so no undo
//! - `{ seek_edit = "previous" | "next" }`: to the clip edge or marker
//!   before or after the playhead
//! - `{ split_playhead = true }`: splits the chosen clips under the
//!   playhead, else every clip there
//! - `{ delete_selected = true, ripple? }`: removes the chosen clips
//! - `{ mark_playhead = label }`: a marker at the playhead
//! - `{ new = { name?, fps?, width?, height? } }` starts an empty edit with
//!   caption, title, two video and two audio tracks
//! - `{ load = document }` replaces the edit with a mod's own
//! - `{ open = path }` reads a `.json` edit; `{ save = true }` writes it
//!   back, `{ save = path }` to a new `.json` file. Once it has a path,
//!   every change is saved as it happens.
//!
//! Agents change the same edit through `moonframe mcp edit` ([`mcp`]),
//! which meets the provider in a folder ([`mailbox`]): the provider keeps
//! the edit there as `current.json` and answers the requests left in its
//! `inbox/` on each tick, with what a click could do and no more.
//!
//! With `[settings] private = true`, Video Studio instead uses the isolated
//! request/reply protocol in [`private`]. No mailbox, publication or ticks.

// keep-sorted start
mod file;
mod here;
pub mod mailbox;
pub mod mcp;
mod panel;
mod private;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
// keep-sorted end

use {
    moonframe_core::Data,
    moonframe_edit::{Document, Editor, Track, TrackKind, ops},
    moonframe_providers::{Handle, Mods, Native},
    serde_json::{Value, json},
    std::path::PathBuf,
};

/// How often agents' requests are answered while mods keep the provider
/// busy (ticks wait for a quiet interval).
const SERVE_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// How many steps `history` lists.
const HISTORY: usize = 30;

#[derive(Default)]
pub struct Edits {
    private: Option<private::Studio>,
    /// The mods that may change the edit (`[settings] editors`).
    editors: Mods,
    /// The mods that may name a file to open or save (`[settings] files`):
    /// a path the user picked, as the media bin's panels give it.
    files: Mods,
    editor: Editor,
    path: Option<PathBuf>,
    dirty: bool,
    error: Option<String>,
    error_seq: u64,
    playhead: f64,
    selected: Vec<String>,
    /// The folder agents' requests come through.
    mailbox: PathBuf,
    /// When agents' requests were last answered.
    served: Option<std::time::Instant>,
    /// What `current.json` last held, so an unchanged edit is not written
    /// again.
    shared: Option<Value>,
    /// The file panel a mod in `files` asked a token for.
    panel: Option<panel::Panel>,
}

pub fn native() -> Box<dyn Native> {
    Box::<Edits>::default()
}

/// Serves `moonframe mcp edit` on stdin and stdout until stdin ends,
/// reaching the app's edit through `dir` (else the folder of the app that
/// changed its edit last, [`mailbox::latest_dir`]), on behalf of `agent`.
pub fn serve_stdio(dir: Option<PathBuf>, agent: Option<String>) -> std::io::Result<()> {
    let dir = dir.unwrap_or_else(mailbox::latest_dir);
    let stdin = std::io::stdin();
    mcp::Server::new(&dir, agent).serve(stdin.lock(), std::io::stdout().lock())
}

/// An empty edit with the tracks most videos use.
pub fn blank(name: &str, fps: f64, width: u32, height: u32) -> Document {
    let tracks = [
        ("CC", TrackKind::Caption, "Captions"),
        ("T1", TrackKind::Title, "Titles"),
        ("V2", TrackKind::Video, "B-roll"),
        ("V1", TrackKind::Video, "Camera"),
        ("A1", TrackKind::Audio, "Voice"),
        ("A2", TrackKind::Audio, "Music"),
    ];
    Document {
        name: name.to_owned(),
        fps,
        width,
        height,
        tracks: tracks
            .iter()
            .map(|(id, kind, label)| Track::new(*id, *kind, *label))
            .collect(),
        ..Document::default()
    }
}

impl Native for Edits {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        match host.settings().get("private") {
            Some(Data::Bool(true)) => {
                self.private = Some(private::Studio::new(host.settings()));
                return Ok(());
            },
            None | Some(Data::Bool(false)) => {},
            _ => return Err("edit.private must be a boolean".into()),
        }
        self.mailbox = match host.settings().get("folder").and_then(Data::as_str) {
            Some(dir) if !dir.is_empty() => file::expand(dir),
            _ => mailbox::own_dir(),
        };
        self.editors = Mods::from_settings(host.settings(), "editors");
        self.files = Mods::from_settings(host.settings(), "files");
        // The agents this app starts are offered this folder.
        mailbox::set_dir(&self.mailbox);
        let file = host
            .settings()
            .get("file")
            .and_then(Data::as_str)
            .map(str::to_owned);
        self.start_with(file.as_deref());
        self.publish(host);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        self.private.is_none()
    }

    fn tick(&mut self, host: &Handle) {
        if self.private.is_none() {
            self.serve_agents(host);
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if from.is_empty() && message.get("closed").and_then(Data::as_bool) == Some(true) {
            if let (Some(studio), Some(window)) = (&mut self.private, host.origin().window()) {
                studio.close(window);
            }
            return;
        }
        if let Some(studio) = &mut self.private {
            return studio.receive(host, from, message);
        }
        let json = moonframe_providers::to_json(&message);
        let asked = json
            .as_object()
            .filter(|map| map.len() == 1)
            .and_then(|map| map.get("panel"))
            .and_then(Value::as_str);
        if let Some(kind) = asked {
            if let Err(why) = self.ask_panel(host, from, kind) {
                self.fail(why);
                self.publish(host);
            }
            return;
        }
        match self.allowed(from, &json) {
            Ok(()) => self.handle(&json, from),
            Err(why) => self.fail(why),
        }
        // Ticks come only after a quiet interval, so a stream of messages
        // (scrubbing) would hold agents' requests back: answer them here
        // too, at most every interval.
        if self.served.is_none_or(|at| at.elapsed() >= SERVE_EVERY) {
            self.serve_agents(host);
        }
        self.publish(host);
    }
}

impl Edits {
    /// Answers the agents' requests waiting in the mailbox.
    fn serve_agents(&mut self, host: &Handle) {
        self.served = Some(std::time::Instant::now());
        let waiting = mailbox::waiting(&self.mailbox);
        if waiting.is_empty() {
            return;
        }
        for (name, request) in waiting {
            let reply = match request {
                Some(Value::Object(map))
                    if map.keys().all(|k| mailbox::ALLOWED.contains(&k.as_str())) =>
                {
                    let seq = self.error_seq;
                    self.handle(&Value::Object(map), AGENT);
                    let failed = (self.error_seq != seq)
                        .then(|| self.error.clone())
                        .flatten();
                    json!({
                        "error": failed,
                        "revision": self.editor.revision,
                        "duration": self.editor.document.duration(),
                    })
                },
                Some(_) => {
                    json!({ "error": format!("an agent may ask only {}", mailbox::ALLOWED.join(", ")) })
                },
                None => json!({ "error": "not a request" }),
            };
            mailbox::answer(&self.mailbox, &name, &reply);
        }
        self.publish(host);
    }
}

/// The sender of the requests from the mailbox: agents. No mod is called
/// this (a mod's name has no `:`).
pub(crate) const AGENT: &str = "mailbox:agent";

/// The most values `app.edit` holds with its document as a table: a
/// publish may hold 10,000 in all, and an edit of a couple of thousand
/// clips holds more.
const DOCUMENT_BUDGET: usize = 9_000;

/// The longest string a view's props take: a large edit's JSON goes in
/// parts of at most this.
const PART: usize = 1 << 20;

/// `published` as `app.edit` can carry it: past the budget, the document
/// goes as JSON text, `document_json` (a list of parts of at most 1 MiB,
/// which `ui.tracks` takes as its `document`), and `document` is nil, so
/// the edit keeps updating.
pub(crate) fn fit(mut published: Value) -> Value {
    if values(&published) > DOCUMENT_BUDGET
        && let Some(map) = published.as_object_mut()
        && let Some(document) = map.remove("document")
    {
        let parts = parts(&document.to_string(), PART)
            .into_iter()
            .map(Value::String)
            .collect();
        map.insert("document_json".to_owned(), Value::Array(parts));
    }
    // The selection counts too: past the budget it goes as JSON text,
    // `selected_json`, one value, as the document does.
    if values(&published) > DOCUMENT_BUDGET
        && let Some(map) = published.as_object_mut()
        && let Some(selected) = map.remove("selected")
    {
        map.insert(
            "selected_json".to_owned(),
            Value::String(selected.to_string()),
        );
        map.insert("selected".to_owned(), Value::Array(Vec::new()));
    }
    published
}

/// `text` in pieces of at most `most` bytes, each cut between characters.
pub(crate) fn parts(text: &str, most: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut cut = rest.len().min(most);
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        let (part, tail) = rest.split_at(cut);
        out.push(part.to_owned());
        rest = tail;
    }
    out
}

/// How many values a publish of `value` counts.
pub(crate) fn values(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(values).sum(),
        Value::Object(map) => map.values().map(values).sum(),
        _ => 0,
    }
}

/// An app's own folder goes when it closes, so an agent never finds an
/// edit no one answers for.
impl Drop for Edits {
    fn drop(&mut self) {
        if !self.mailbox.as_os_str().is_empty() && self.mailbox == mailbox::own_dir() {
            let _ = std::fs::remove_dir_all(&self.mailbox);
        }
    }
}

impl Edits {
    /// Opens the `file` setting's edit, or starts one there when it does not
    /// exist yet. The setting goes through the same check as a message's
    /// path (absolute, `.json`): a path that fails it leaves the edit
    /// unsaved, saying why, rather than writing anywhere the setting names.
    pub(crate) fn start_with(&mut self, file: Option<&str>) {
        self.editor.replace(blank("Untitled", 25.0, 1920, 1080));
        let Some(path) = file.filter(|p| !p.is_empty()) else {
            return;
        };
        match file::checked(&file::expand(path)) {
            Ok(path) if path.exists() => self.open(&path),
            Ok(path) => self.path = Some(path),
            Err(why) => self.fail(format!("the `file` setting: {why}")),
        }
    }

    /// Whether the mod `from` may send `message`: a file named to open or
    /// save takes a mod in `files` and the token of the panel it asked for
    /// (`panel.rs`), anything else one in `editors`.
    pub(crate) fn allowed(&mut self, from: &str, message: &Value) -> Result<(), String> {
        let names_a_file =
            message.get("open").is_some() || message.get("save").is_some_and(Value::is_string);
        // A message naming a file carries that alone, so the `files` gate
        // never lets an edit action through with it.
        if names_a_file
            && message.as_object().is_some_and(|map| {
                map.keys()
                    .any(|key| key != "open" && key != "save" && key != "token")
            })
        {
            return Err("a message naming a file to open or save carries nothing else".to_owned());
        }
        let (list, name) = if names_a_file {
            (&self.files, "files")
        } else {
            (&self.editors, "editors")
        };
        if list.allows(from) {
            if names_a_file {
                let kind = if message.get("open").is_some() {
                    "open"
                } else {
                    "save"
                };
                self.redeem(kind, message)?;
            }
            Ok(())
        } else {
            Err(format!(
                "`{}` isn't in the edit provider's {name}",
                moonframe_providers::owner(from)
            ))
        }
    }

    fn fail(&mut self, why: impl Into<String>) {
        self.error = Some(why.into());
        self.error_seq += 1;
    }

    /// Acts on one message; `from` is the mod that sent it.
    pub(crate) fn handle(&mut self, message: &Value, from: &str) {
        let before = self.editor.revision;
        if let Some(t) = message.get("seek").and_then(Value::as_f64) {
            self.playhead = if t.is_finite() {
                self.editor.document.snap(t.max(0.0))
            } else {
                0.0
            };
            return;
        }
        if let Some(ids) = message.get("select") {
            // No more ids than an edit has clips, and only its own: kept
            // with one pass over the edit, whatever was sent.
            let clips: std::collections::HashSet<&str> = self
                .editor
                .document
                .tracks
                .iter()
                .flat_map(|t| t.clips.iter().map(|c| c.id.as_str()))
                .collect();
            let mut chosen: Vec<String> = Vec::new();
            for id in ids
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .take(ops::MOST_CLIPS)
            {
                if clips.contains(id) && !chosen.iter().any(|c| c == id) {
                    chosen.push(id.to_owned());
                }
            }
            self.selected = chosen;
            return;
        }
        if let Some(way) = message.get("seek_edit").and_then(Value::as_str) {
            self.playhead = here::edge(&self.editor.document, self.playhead, way == "next");
            return;
        }
        let at_hand = if message.get("split_playhead").is_some() {
            Some((
                here::split(&self.editor.document, self.playhead, &self.selected),
                "Split at playhead",
            ))
        } else if message.get("delete_selected").is_some() {
            let ripple = message
                .get("ripple")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let label = if ripple {
                "Ripple delete"
            } else {
                "Delete"
            };
            Some((
                here::remove(&self.editor.document, &self.selected, ripple),
                label,
            ))
        } else if let Some(label) = message.get("mark_playhead") {
            Some((
                vec![here::mark(self.playhead, label.as_str().unwrap_or(""))],
                "Add marker",
            ))
        } else {
            None
        };
        if let Some((ops, label)) = at_hand {
            if let Err(why) = self.editor.apply(&ops, Some(label), "you") {
                self.fail(why);
            }
        } else if let Some(apply) = message.get("apply") {
            let ops = match apply.get("ops") {
                Some(list) => ops::from_value(list.clone()),
                None => ops::from_value(apply.clone()),
            };
            let label = message
                .get("label")
                .or_else(|| apply.get("label"))
                .and_then(Value::as_str);
            let by = message.get("by").and_then(Value::as_str).unwrap_or("you");
            // Checked on what was parsed, as it will be applied: an agent
            // adds no media, as files come only from the user's own picks.
            let ops = ops.and_then(|ops| {
                if from == AGENT && ops.iter().any(|op| matches!(op, ops::Op::AddMedia { .. })) {
                    Err(
                        "an agent may not add media: files come from the user's own picks"
                            .to_owned(),
                    )
                } else {
                    Ok(ops)
                }
            });
            match ops.and_then(|ops| self.editor.apply(&ops, label, by)) {
                Ok(()) => self.error = None,
                Err(why) => self.fail(why),
            }
        } else if message.get("undo").is_some() {
            self.editor.undo();
        } else if message.get("redo").is_some() {
            self.editor.redo();
        } else if let Some(new) = message.get("new") {
            let name = new
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Untitled");
            let fps = new
                .get("fps")
                .and_then(Value::as_f64)
                .filter(|f| *f > 0.0 && *f <= 240.0)
                .unwrap_or(25.0);
            let dim = |key: &str, default: u32| {
                new.get(key)
                    .and_then(Value::as_u64)
                    .map_or(default, |n| n.clamp(16, 16384) as u32)
            };
            self.editor
                .replace(blank(name, fps, dim("width", 1920), dim("height", 1080)));
            self.selected.clear();
            self.path = None;
            self.dirty = false;
            self.error = None;
            return;
        } else if let Some(doc) = message.get("load") {
            match Document::from_value(doc.clone())
                .and_then(|doc| doc.within_bounds().map(|()| doc))
            {
                Ok(doc) => {
                    // Another edit: it is saved nowhere until saved as, so
                    // it never lands on the file of the one it replaces.
                    self.editor.replace(doc);
                    self.path = None;
                    self.selected.clear();
                    self.dirty = true;
                    self.error = None;
                },
                Err(why) => self.fail(why),
            }
        } else if let Some(path) = message.get("open").and_then(Value::as_str) {
            self.open(&file::expand(path));
            return;
        } else if let Some(save) = message.get("save") {
            if let Some(path) = save.as_str() {
                // Save As: the new file becomes the edit's only once it is
                // written, so a failed one leaves autosave where it was.
                let written = file::checked(&file::expand(path))
                    .and_then(|path| file::write(&path, &self.editor.document).map(|()| path));
                match written {
                    Ok(path) => {
                        self.path = Some(path);
                        self.dirty = false;
                        self.error = None;
                    },
                    Err(why) => self.fail(why),
                }
                return;
            }
            self.save();
            return;
        } else {
            return self
                .fail("the edit provider takes apply, undo, redo, new, load, open and save");
        }
        if self.editor.revision != before {
            self.changed();
        }
    }

    fn changed(&mut self) {
        if !self.selected.is_empty() {
            let clips: std::collections::HashSet<&str> = self
                .editor
                .document
                .tracks
                .iter()
                .flat_map(|t| t.clips.iter().map(|c| c.id.as_str()))
                .collect();
            self.selected.retain(|id| clips.contains(id.as_str()));
        }
        self.dirty = true;
        if self.path.is_some() {
            self.save();
        }
    }

    fn open(&mut self, path: &std::path::Path) {
        match file::checked(path).and_then(|path| file::read(&path).map(|doc| (path, doc))) {
            Ok((path, doc)) => {
                self.editor.replace(doc);
                self.selected.clear();
                self.path = Some(path);
                self.dirty = false;
                self.error = None;
            },
            Err(why) => self.fail(why),
        }
    }

    fn save(&mut self) {
        let Some(path) = self.path.clone() else {
            return self.fail("no file to save to yet: send { save = path }");
        };
        match file::write(&path, &self.editor.document) {
            Ok(()) => {
                // Saved: an earlier failure no longer stands.
                self.dirty = false;
                self.error = None;
            },
            Err(why) => self.fail(why),
        }
    }

    pub(crate) fn published(&self) -> Value {
        let editor = &self.editor;
        let history: Vec<Value> = editor
            .history()
            .iter()
            .rev()
            .take(HISTORY)
            .rev()
            .map(|step| json!({ "label": step.label, "by": step.by }))
            .collect();
        json!({
            "document": editor.document.to_value(),
            "revision": editor.revision,
            "path": self.path.as_ref().map(|p| p.display().to_string()),
            "dirty": self.dirty,
            "can_undo": editor.can_undo(),
            "can_redo": editor.can_redo(),
            "undo_label": editor.undo_label(),
            "redo_label": editor.redo_label(),
            "history": history,
            "duration": editor.document.duration(),
            "error": self.error,
            "error_seq": self.error_seq,
            "playhead": self.playhead,
            "selected": self.selected,
        })
    }

    fn publish(&mut self, host: &Handle) {
        let published = self.published();
        if self.shared.as_ref() != Some(&published) && !self.mailbox.as_os_str().is_empty() {
            let _ = mailbox::write(&self.mailbox.join("current.json"), &published);
            self.shared = Some(published.clone());
        }
        host.publish_json(&fit(published));
    }
}
