//! A person's save of a page a wiki run holds, still waiting as the app
//! quits. Its agent may still be writing then, so the run is not ended and
//! the save not written: it is kept in the vault's own folder, which the
//! agent cannot write, and written as the person's when the vault next
//! opens, after the run is salvaged.

use {
    super::super::session::VaultSession,
    crate::Error,
    serde::{Deserialize, Serialize},
    std::{
        fs,
        path::{Path, PathBuf},
    },
};

/// Where held saves wait, out of the agent's reach.
const HELD: &str = ".commonplace/wiki/held";

#[derive(Serialize, Deserialize)]
struct Held {
    path: String,
    text: String,
    base: Option<String>,
    /// From a writer that is not one of the person's editors: written as
    /// an agent's, through the same authorship checks as when it was sent.
    automated: bool,
}

/// The held folder, when it is a real folder of the vault's own and not a
/// link leading elsewhere.
fn folder(root: &Path) -> Option<PathBuf> {
    let real = root.canonicalize().ok()?.join(HELD);
    (root.join(HELD).canonicalize().ok()? == real).then_some(real)
}

/// What `keep` names a file: a ULID and `.json`.
fn kept_name(file: &Path) -> bool {
    file.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".json"))
        .is_some_and(|id| id.len() == 26 && id.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Keeps `path`'s edit until the vault next opens.
pub(in crate::provider) fn keep(
    root: &Path,
    path: &str,
    text: &str,
    base: Option<&str>,
    automated: bool,
) -> Result<(), Error> {
    fs::create_dir_all(root.join(HELD))?;
    let folder = folder(root)
        .ok_or_else(|| Error::Invalid(format!("{HELD} is not the vault's own folder")))?;
    let held = Held {
        path: path.to_string(),
        text: text.to_string(),
        base: base.map(str::to_string),
        automated,
    };
    let bytes = serde_json::to_vec(&held).map_err(|error| Error::Invalid(error.to_string()))?;
    crate::write::atomic_write(
        &folder.join(format!("{}.json", crate::text::ulid())),
        &bytes,
    )
}

/// Writes the kept edits, oldest first, each as whoever sent it; one that
/// fails for a reason that may pass stays for the next opening, and one
/// refused as rewriting a person's text is dropped, as it would have been.
pub(super) fn write_kept(vault: &mut VaultSession) {
    let Some(folder) = folder(vault.root()) else {
        return;
    };
    let Ok(entries) = fs::read_dir(&folder) else {
        return;
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|file| kept_name(file))
        .collect();
    files.sort();
    let stamp = super::super::actions::stamp();
    for file in files {
        // Only what `keep` writes: a plain file, for a page a run holds. One
        // that cannot be read now is left for the next opening; one read and
        // found to be something else is dropped.
        if !fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file()) {
            continue;
        }
        let Ok(bytes) = fs::read(&file) else {
            tracing::warn!(target: "commonplace", file = %file.display(), "a save kept at quit could not be read; left for later");
            continue;
        };
        let held = serde_json::from_slice::<Held>(&bytes)
            .ok()
            .filter(|held| crate::wiki::agent_writes(&held.path));
        let Some(held) = held else {
            tracing::warn!(target: "commonplace", file = %file.display(), "not a save kept at quit; left out");
            let _ = fs::remove_file(&file);
            continue;
        };
        let written = vault.acting_as(held.automated, |vault| {
            vault.write(&held.path, &held.text, held.base.as_deref(), &stamp)
        });
        match written {
            Ok(_) => {
                let _ = fs::remove_file(&file);
            },
            Err(error @ Error::Locked(_)) => {
                tracing::warn!(target: "commonplace", path = %held.path, %error, "a save kept at quit was refused");
                let _ = fs::remove_file(&file);
            },
            Err(error) => {
                tracing::warn!(target: "commonplace", path = %held.path, %error, "a save kept at quit could not be written");
            },
        }
    }
}
