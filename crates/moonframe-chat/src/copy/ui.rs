//! A copy that is only a window, as Saved UIs shares one.

use {
    super::{Copy, WINDOW},
    serde_json::Value,
    std::path::{Path, PathBuf},
};

/// A `.simple` file with a window and no conversation.
pub struct UiCopy(Copy);

/// Reads the window-only copy at `path`, which may have been made to do harm.
pub fn ui_copy(path: &Path) -> Result<UiCopy, String> {
    let copy = Copy::read(path)?;
    if !copy.has_window() {
        return Err("this copy has no window".to_owned());
    }
    if !copy.messages.is_empty() {
        return Err("this copy holds a conversation: share only its UI".to_owned());
    }
    Ok(UiCopy(copy))
}

impl UiCopy {
    pub fn title(&self) -> &str {
        &self.0.title
    }

    /// What the window had saved.
    pub fn state(&self) -> Option<&Value> {
        self.0.state.as_ref()
    }

    /// Puts its files in the new folder `folder`, only the user's to read,
    /// and says where its window is there.
    pub fn unpack(&self, folder: &Path) -> Result<PathBuf, String> {
        self.0
            .unpack(folder)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
        Ok(folder.join(WINDOW))
    }
}
