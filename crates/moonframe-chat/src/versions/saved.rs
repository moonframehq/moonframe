//! The saved UIs: each a mod `saved-<n>` in the user's own folder, as a
//! chat's window is one, with its record beside its files.

use {
    super::files::{self, Files, RECORD},
    crate::{now_ms, place},
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::{
        fs,
        path::{Path, PathBuf},
    },
};

// Hidden from both file collectors. Survives an interrupted update and restart.
const UPDATING: &str = ".updating";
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
    /// The Mac app it is exported as, kept through edits and renames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) app: Option<super::apps::Exported>,
}

pub(super) fn list(bookmarks: &[Saved]) -> Value {
    let list: Vec<Value> = bookmarks
        .iter()
        .map(|saved| {
            json!({
                "id": saved.id, "name": saved.name, "from": saved.from,
                "missing_board": saved.missing_board,
                "updated": saved.updated.to_string(), "ago": super::ago(saved.updated), "sketch": saved.sketch,
            })
        })
        .collect();
    json!({ "list": list })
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

    /// Even two changes in the same millisecond invalidate an open share dialog.
    pub(super) fn advance(&mut self) {
        self.updated = now_ms().max(self.updated.saturating_add(1));
    }

    /// An interrupted update may have replaced any subset of the files. Keep
    /// offering Update and refuse to share until a whole replacement succeeds.
    pub(super) fn incomplete(&self, mods: &Path) -> bool {
        !matches!(self.folder(mods).join(UPDATING).symlink_metadata(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound)
    }

    pub(super) fn changed(&self, mods: &Path, live: &Path) -> Result<bool, String> {
        Ok(self.incomplete(mods) || files::read(live)?.as_ref() != Some(&self.files(mods)?))
    }

    pub(super) fn replace(&self, mods: &Path, files: &Files) -> Result<(), String> {
        let folder = self.folder(mods);
        if !folder.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            return Err("The saved UI’s folder is missing or linked.".to_owned());
        }
        let marker = folder.join(UPDATING);
        files::put(&marker, b"").map_err(|error| error.to_string())?;
        files::write(&folder, files)?;
        self.write(mods)?;
        fs::remove_file(marker).map_err(|error| error.to_string())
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
