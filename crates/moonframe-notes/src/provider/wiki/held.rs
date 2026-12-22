//! A person's save of a page a wiki run holds, still waiting as the app
//! quits. Its agent may still be writing then, so the run is not ended and
//! the save not written: it is kept in the vault's own folder, which the
//! agent cannot write, and written as the person's when the vault next
//! opens, after the run is salvaged.

use {
    super::super::session::VaultSession,
    crate::Error,
    serde::{Deserialize, Serialize},
    std::{fs, path::Path},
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

/// Keeps `path`'s edit until the vault next opens.
pub(in crate::provider) fn keep(
    root: &Path,
    path: &str,
    text: &str,
    base: Option<&str>,
    automated: bool,
) -> Result<(), Error> {
    let folder = root.join(HELD);
    fs::create_dir_all(&folder)?;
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
    let Ok(entries) = fs::read_dir(vault.root().join(HELD)) else {
        return;
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    files.sort();
    let stamp = super::super::actions::stamp();
    for file in files {
        // Only what `keep` writes: a plain file, for a page a run holds. One
        // that cannot be read now is left for the next opening; one read and
        // found to be something else is dropped.
        let plain = fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file());
        let Ok(bytes) = fs::read(&file) else {
            tracing::warn!(target: "commonplace", file = %file.display(), "a save kept at quit could not be read; left for later");
            continue;
        };
        let held = serde_json::from_slice::<Held>(&bytes)
            .ok()
            .filter(|held| plain && crate::wiki::agent_writes(&held.path));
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
