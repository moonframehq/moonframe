//! The saved UIs: each a mod `saved-<n>` in the user's own folder, as a
//! chat's window is one, with its record beside its files.

use {
    super::files::{self, Files, RECORD},
    crate::place,
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::{
        fs,
        path::{Path, PathBuf},
    },
};

const STEM: &str = "saved-";
/// The most kept: each is a mod the app loads.
const MOST: usize = 100;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(super) struct Saved {
    #[serde(skip)]
    pub(super) id: String,
    /// Derived off the UI thread when the bookmark is made, updated or read.
    #[serde(skip)]
    pub(super) missing_board: bool,
    pub(super) name: String,
    pub(super) created: u64,
    pub(super) updated: u64,
    /// The title of the chat it was saved from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) from: Option<String>,
    /// What the window kept then (`app:window-state`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) state: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) sketch: Option<Value>,
}

impl Saved {
    /// Those in `mods`, the oldest first.
    pub(super) fn all(mods: &Path) -> Vec<Self> {
        let mut all: Vec<Self> = fs::read_dir(mods)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let id = entry.file_name().into_string().ok()?;
                id.strip_prefix(STEM)?.parse::<u32>().ok()?;
                let record = fs::read(entry.path().join(RECORD)).ok()?;
                let mut saved: Self = serde_json::from_slice(&record).ok()?;
                saved.id = id;
                saved.missing_board = super::share::missing_board(saved.state.as_ref());
                Some(saved)
            })
            .collect();
        all.sort_by(|a, b| (a.created, &a.id).cmp(&(b.created, &b.id)));
        all
    }

    /// Puts `self` in a new folder of `mods` with its `files`; `kept` are
    /// there already.
    pub(super) fn add(mut self, mods: &Path, files: &Files, kept: usize) -> Result<Self, String> {
        if kept >= MOST {
            return Err(format!("{MOST} UIs are saved already: delete one first"));
        }
        let folder = place::next(mods, STEM)?;
        self.id = folder
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        // The record first: files with none would be a mod nobody lists.
        let written = self.write(mods).and_then(|()| files::write(&folder, files));
        if let Err(error) = written {
            let _ = fs::remove_dir_all(&folder);
            return Err(error);
        }
        Ok(self)
    }

    pub(super) fn write(&self, mods: &Path) -> Result<(), String> {
        let record = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        let path = self.folder(mods).join(RECORD);
        files::put(&path, &record).map_err(|error| format!("{}: {error}", path.display()))
    }

    pub(super) fn folder(&self, mods: &Path) -> PathBuf {
        mods.join(&self.id)
    }

    pub(super) fn files(&self, mods: &Path) -> Result<Files, String> {
        files::read(&self.folder(mods))?.ok_or_else(|| format!("“{}” has no files", self.name))
    }

    /// One of `app.chat.saved`.
    pub(super) fn shared(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "from": self.from })
    }
}
