//! A path's spellings on a case-insensitive, normalizing disk (macOS):
//! `wiki/Page.md` opens `wiki/page.md`, an NFD name its NFC twin. A run
//! that writes a page under another spelling than history holds it by
//! changes that page, so it is judged as that page, by its recorded name.

use {
    super::super::session::VaultSession,
    crate::{Error, History},
    std::{fs, path::Path},
    unicode_normalization::UnicodeNormalization,
};

/// `path` as a case-insensitive, normalizing disk names it: NFC, lowercase.
fn folded(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase()
}

/// The paths in `head` a case-insensitive, normalizing disk takes for
/// `path` (itself included), as of the commit, not the working folder.
pub(super) fn spellings(history: &History, head: &str, path: &str) -> Result<Vec<String>, Error> {
    let want = folded(path);
    Ok(history
        .paths_at(head)?
        .into_iter()
        .filter(|known| folded(known) == want)
        .collect())
}

/// Whether `a` and `b` under `root` are one file on disk (a case- or
/// form-insensitive disk's two spellings of it).
fn same_file(root: &Path, a: &str, b: &str) -> bool {
    match (fs::metadata(root.join(a)), fs::metadata(root.join(b))) {
        #[cfg(unix)]
        (Ok(a), Ok(b)) => {
            use std::os::unix::fs::MetadataExt;
            a.dev() == b.dev() && a.ino() == b.ino()
        },
        #[cfg(not(unix))]
        (Ok(_), Ok(_)) => true,
        _ => false,
    }
}

/// The run's changed `paths`, each by the name history holds it under:
/// one `head` does not hold, that is on disk the file `head` holds under
/// another spelling, is that page, and is named so again on disk, so it is
/// judged (and taken back) as the page it changed, never as a new one.
pub(super) fn recorded(
    vault: &VaultSession,
    history: &History,
    head: &Option<String>,
    paths: Vec<String>,
) -> Result<Vec<String>, Error> {
    let Some(head) = head else {
        return Ok(paths);
    };
    let mut out: Vec<String> = Vec::with_capacity(paths.len());
    for path in paths {
        let known = spellings(history, head, &path)?;
        let path = if known.contains(&path) {
            path
        } else if let Some(known) = known
            .into_iter()
            .find(|known| same_file(vault.root(), &path, known))
        {
            let from = crate::vault_file(vault.root(), &path)?;
            fs::rename(from, vault.root().join(&known))?;
            known
        } else {
            path
        };
        if !out.contains(&path) {
            out.push(path);
        }
    }
    Ok(out)
}
