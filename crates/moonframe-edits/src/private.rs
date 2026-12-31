//! Private Video Studio projects. The guarded, shown activity in each window
//! owns one editor (including history, picker tokens and media approvals).
//! No file named by a project is itself authority to read a file. In
//! particular, opening a project never enables Cutaway's automatic writes.

// keep-sorted start
mod media;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
// keep-sorted end

use {
    crate::{Edits, file, fit},
    moonframe_core::Data,
    moonframe_edit::ops,
    moonframe_providers::{Handle, Mods, from_json, given, take_save, to_json},
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
    },
};

const OWNER: &str = "video-studio#shown";
const PICK: &str = "Choose this file in Video Studio’s file picker.";

pub(super) struct Studio {
    editors: Mods,
    files: Mods,
    windows: BTreeMap<u64, Project>,
}

impl Studio {
    pub(super) fn new(settings: &Data) -> Self {
        Self {
            editors: Mods::from_settings(settings, "editors"),
            files: Mods::from_settings(settings, "files"),
            windows: BTreeMap::new(),
        }
    }

    pub(super) fn close(&mut self, window: u64) {
        self.windows.remove(&window);
    }

    pub(super) fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        // An absent origin broadcasts. Mods::allows alone includes child
        // components, which must never inherit the activity's authority.
        let Some(window) = host.origin().window() else {
            return;
        };
        if from != OWNER || !self.editors.allows(from) {
            return;
        }
        let project = self.windows.entry(window).or_default();
        let reply = project
            .request(&to_json(&message), self.files.allows(from))
            .unwrap_or_else(|why| Data::map([("problem", Data::String(why))]));
        host.send(from, reply);
    }
}

struct Project {
    edit: Edits,
    filename: Option<String>,
    // Only picked media may be probed or decoded, even on reopening a
    // project pointing at another window's previously granted file.
    picked: BTreeMap<String, PathBuf>,
}

impl Default for Project {
    fn default() -> Self {
        let mut edit = Edits::default();
        edit.start_with(None);
        Self {
            edit,
            filename: None,
            picked: BTreeMap::new(),
        }
    }
}

fn reply(value: Value) -> Result<Data, String> {
    from_json(&value).map_err(|_| "The project is too complex to display.".into())
}

impl Project {
    fn request(&mut self, msg: &Value, files: bool) -> Result<Data, String> {
        let fields = msg.as_object().ok_or("Expected a Video Studio request.")?;
        if let Some(kind) = msg.get("panel").and_then(Value::as_str) {
            if !files || fields.len() != 1 || !matches!(kind, "open" | "save" | "import") {
                return Err(PICK.into());
            }
            return self.edit.issue_panel(kind);
        }
        if let Some(kind) = ["open", "save", "import"]
            .into_iter()
            .find(|k| fields.contains_key(*k))
        {
            if !files || fields.len() != 2 || !fields.contains_key("token") {
                return Err(PICK.into());
            }
            self.edit.redeem(kind, msg)?;
            self.chosen(kind, &msg[kind])?;
            return self.snapshot();
        }
        if fields.len() == 1 && msg["watch"] == true {
            self.edit.panel = None;
            return self.snapshot();
        }
        if fields.len() == 1 && msg["preview"] == true {
            if !files {
                return Err(PICK.into());
            }
            return self.preview();
        }
        // Keep the file-taking Cutaway commands (including load and
        // implicit save) out of the operation dispatcher entirely.
        let Some(action) = fields
            .keys()
            .find(|key| !matches!(key.as_str(), "label" | "ripple"))
        else {
            return Err("Missing edit action.".into());
        };
        let action = action.as_str();
        if !fields.keys().all(|key| {
            key == action
                || (action == "apply" && key == "label")
                || (action == "delete_selected" && key == "ripple")
        }) {
            return Err("Send one edit at a time.".into());
        }
        self.edit.error = None;
        match action {
            "apply" => {
                let ops = ops::from_value(msg["apply"].clone())?;
                if ops.iter().any(|op| matches!(op, ops::Op::AddMedia { .. })) {
                    return Err(PICK.into());
                }
                self.apply(&ops, msg["label"].as_str())?;
            },
            "new" => {
                self.edit.handle(msg, OWNER);
                self.reset(None);
            },
            "seek" | "seek_edit" | "select" => {
                self.edit.handle(msg, OWNER);
                // Scrubbing must not serialize or transmit the document.
                if action != "select" {
                    return reply(json!({"playhead":self.edit.playhead}));
                }
                return reply(json!({"selection":fit(json!({"selected":self.edit.selected}))}));
            },
            "undo" | "redo" | "split_playhead" | "delete_selected" | "mark_playhead" => {
                self.edit.handle(msg, OWNER);
                if let Some(why) = self.edit.error.take() {
                    return Err(why);
                }
            },
            _ => return Err("Unknown edit action.".into()),
        }
        self.snapshot()
    }

    fn apply(&mut self, ops: &[ops::Op], label: Option<&str>) -> Result<(), String> {
        if ops.is_empty() {
            return Ok(());
        }
        self.edit.editor.apply(ops, label, "you")?;
        self.edit.changed();
        Ok(())
    }

    fn snapshot(&self) -> Result<Data, String> {
        let mut view = self.edit.published();
        view["filename"] = json!(self.filename);
        // Passing JSON to ui.tracks avoids copying a Lua tree of thousands
        // of fields back through the view reader on every playhead move.
        let mut view = fit(view);
        if let Some(document) = view.get("document") {
            let timeline = crate::parts(&document.to_string(), crate::PART);
            view["document_json"] = json!(timeline);
        }
        // A project can contain deeply nested app-specific metadata.
        // Preserve it in the timeline JSON even when it cannot cross as
        // a table. Never leave an old view in front of a replacement edit.
        let mut envelope = json!({"project":view});
        if let Ok(data) = from_json(&envelope) {
            return Ok(data);
        }
        envelope["project"]["document"] = Value::Null;
        reply(envelope)
    }

    fn reset(&mut self, filename: Option<String>) {
        self.filename = filename;
        self.edit.playhead = 0.;
        self.edit.selected.clear();
        self.edit.dirty = false;
        self.edit.error = None;
        self.edit.panel = None;
        self.picked.clear();
    }

    fn chosen(&mut self, kind: &str, value: &Value) -> Result<(), String> {
        if kind == "import" {
            return self.import(value.as_array().ok_or(PICK)?);
        }
        let path = file::checked(Path::new(value.as_str().ok_or(PICK)?))?;
        let filename = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        if kind == "open" {
            let real = approved(&path)?;
            let doc = file::read(&file::checked(&real)?)?;
            self.edit.editor.replace(doc);
            self.reset(filename);
            return Ok(());
        }
        if !take_save(OWNER, &path) {
            return Err(PICK.into());
        }
        // Only the save dialog grants a write, once. Never retain a path
        // on Edits: subsequent undo, trim etc. stay in memory until Save.
        file::write(&path, &self.edit.editor.document)?;
        self.filename = filename;
        self.edit.dirty = false;
        Ok(())
    }
}

fn approved(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(PICK.into());
    }
    let real = path.canonicalize().map_err(|_| PICK)?;
    let granted = |path: &Path| given::given(path, |recipient| recipient == OWNER);
    if !granted(&real) || real.parent().is_some_and(granted) || !real.is_file() {
        return Err(PICK.into());
    }
    Ok(real)
}
