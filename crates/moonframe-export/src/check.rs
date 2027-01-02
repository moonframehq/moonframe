//! Runs the player in the staged app: for its own check, or as a preview.

use {
    crate::{Cancel, Error, Staged, at, cancel::last},
    serde::{Deserialize, Serialize},
    std::{env, path::Path, process::Command, time::Duration},
};

/// What the player found in trying the app, with an edit, a quit and a launch.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CheckReport {
    pub ok: bool,
    #[serde(default)]
    pub problems: Vec<CheckProblem>,
    /// The parts whose edits came back. The user tries the others.
    #[serde(default)]
    pub exercised: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CheckProblem {
    pub message: String,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub fix: Option<String>,
}

const LIMIT: Duration = Duration::from_secs(120);

impl Staged {
    /// Has the app check itself on a store that is thrown away. A report that
    /// is not `ok` is an answer, and not an error.
    pub fn check(&self, cancel: &Cancel) -> Result<CheckReport, Error> {
        let store = self.scratch("check-")?;
        let mut command = player(self, store.path());
        let output = cancel.run(command.arg("--check"), LIMIT)?;
        let said = String::from_utf8_lossy(&output.out);
        let report = said.trim().lines().last();
        let report = report.and_then(|line| serde_json::from_str::<CheckReport>(line).ok());
        // One that died after saying so did not do well.
        let report = report.filter(|report| report.ok == output.ok);
        report.ok_or_else(|| Error::Tool {
            tool: "the app\u{2019}s check".to_owned(),
            said: last(&output.err),
        })
    }

    /// A folder only the user can open, gone once dropped.
    pub(crate) fn scratch(&self, prefix: &str) -> Result<tempfile::TempDir, Error> {
        let folder = self.folder.path();
        tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(folder)
            .map_err(at(folder))
    }
}

/// The staged app's player, keeping all it writes in `store`. It hears nothing
/// of how the app that exports was started.
pub(crate) fn player(staged: &Staged, store: &Path) -> Command {
    let mut command = Command::new(staged.executable());
    command.arg("--store").arg(store);
    for (name, _) in env::vars_os() {
        if name.to_string_lossy().starts_with("MOONFRAME_") {
            command.env_remove(name);
        }
    }
    for folder in ["CACHE", "CONFIG", "DATA", "STATE"] {
        let path = store.join("xdg").join(folder.to_lowercase());
        command.env(format!("XDG_{folder}_HOME"), path);
    }
    command
}
