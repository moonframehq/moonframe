//! What is kept of the plugins' versions, in a file beside `packages.toml`:
//! an older Moonframe refuses a list with fields it does not know.

use {
    serde::{Deserialize, Serialize},
    std::{collections::BTreeMap, fs, io::ErrorKind, path::Path},
};

const FILE: &str = "plugin-updates.toml";

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Record {
    /// Newer versions wait for a click.
    #[serde(default)]
    pub(super) ask: bool,
    #[serde(default)]
    pub(super) plugin: BTreeMap<String, Kept>,
}

/// One plugin, by its id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Kept {
    /// The version installed: its commit, or a digest of its copy.
    #[serde(default)]
    pub(super) installed: String,
    /// The same of the one kept to go back to, as it was installed: its files
    /// may hold the user's edits.
    #[serde(default)]
    pub(super) before: String,
    /// The version the user went back from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) left: Option<String>,
    /// It came from the reviewed list, and follows it.
    #[serde(default)]
    pub(super) reviewed: bool,
    /// The newer version the user was told of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) told: Option<String>,
}

impl Record {
    pub(super) fn read(own: &Path) -> Result<Self, String> {
        let path = own.join(FILE);
        match fs::read_to_string(&path) {
            Ok(text) => {
                toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))
            },
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }

    pub(super) fn write(&self, own: &Path) -> Result<(), String> {
        let path = own.join(FILE);
        let failed = |error: std::io::Error| format!("{}: {error}", path.display());
        let text = toml::to_string(self).map_err(|error| error.to_string())?;
        fs::create_dir_all(own).map_err(failed)?;
        // Written beside it first, so nobody reads half of it.
        let written = own.join(format!(".{FILE}-{}", std::process::id()));
        fs::write(&written, text)
            .and_then(|()| fs::rename(&written, &path))
            .map_err(failed)
    }

    pub(super) fn of(&self, id: &str) -> Option<&Kept> {
        self.plugin.get(id)
    }
}
