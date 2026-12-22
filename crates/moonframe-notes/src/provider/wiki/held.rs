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
}

/// Keeps `path`'s edit until the vault next opens.
pub(in crate::provider) fn keep(
    root: &Path,
    path: &str,
    text: &str,
    base: Option<&str>,
) -> Result<(), Error> {
    let folder = root.join(HELD);
    fs::create_dir_all(&folder)?;
    let held = Held {
        path: path.to_string(),
        text: text.to_string(),
        base: base.map(str::to_string),
    };
    let bytes = serde_json::to_vec(&held).map_err(|error| Error::Invalid(error.to_string()))?;
    crate::write::atomic_write(
        &folder.join(format!("{}.json", crate::text::ulid())),
        &bytes,
    )
}

/// Writes the kept edits, oldest first, as the person's; one that fails
/// stays for the next opening.
pub(super) fn write_kept(vault: &VaultSession) {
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
        let Some(held) = fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Held>(&bytes).ok())
        else {
            continue;
        };
        match vault.write(&held.path, &held.text, held.base.as_deref(), &stamp) {
            Ok(_) => {
                let _ = fs::remove_file(&file);
            },
            Err(error) => {
                tracing::warn!(target: "commonplace", path = %held.path, %error, "a save kept at quit could not be written");
            },
        }
    }
}
