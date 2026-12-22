//! Briefings in the wiki loop (VAULT.md section 9): where a `brief` run's
//! briefing (or a lint run's report) goes, and a briefing's HTML belonging
//! with its companion note: when the companion is a person's (`owner:
//! human`), a run's change to the HTML is theirs to accept, as for any page
//! of theirs.

use {
    super::{super::session::VaultSession, BY},
    crate::{Error, History, briefing, proposals, wiki},
    std::fs,
    unicode_normalization::UnicodeNormalization,
};

/// Where run `op` on `title` writes its briefing, without extension: a
/// `brief` run's is its work, a lint run's its report; others write none.
pub(super) fn place(vault: &VaultSession, op: &str, title: &str, today: &str) -> Option<String> {
    let topic = match op {
        "brief" => title,
        "lint" => "wiki health",
        _ => return None,
    };
    Some(briefing::base_path(vault.root(), today, topic))
}

/// `path` as a case-insensitive, normalizing disk names it: NFC, lowercase.
fn folded(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase()
}

/// The paths in `head` a case-insensitive, normalizing disk takes for
/// `path` (itself included), as of the commit, not the working folder.
fn spellings(history: &History, head: &str, path: &str) -> Result<Vec<String>, Error> {
    let want = folded(path);
    Ok(history
        .paths_at(head)?
        .into_iter()
        .filter(|known| folded(known) == want)
        .collect())
}

/// Whether the briefing HTML `path` is a person's: a companion beside it
/// says `owner: human` as of `head`. The companion is matched as the disk
/// pairs files, in any case and Unicode form (`B.html` with `b.md`). A
/// history that cannot be read fails the run, never passes the check.
pub(super) fn theirs(history: &History, head: &Option<String>, path: &str) -> Result<bool, Error> {
    let (Some(companion), Some(head)) = (briefing::companion_of_any(path), head) else {
        return Ok(false);
    };
    for candidate in spellings(history, head, &companion)? {
        if history
            .read(head, &candidate)?
            .is_some_and(|text| wiki::owned_by_human(&text))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The spelling `head` holds `path` under, when it is another one the disk
/// takes for it (`a.html` for an agent's `A.html`).
fn other_spelling(
    history: &History,
    head: &Option<String>,
    path: &str,
) -> Result<Option<String>, Error> {
    let Some(head) = head else {
        return Ok(None);
    };
    Ok(spellings(history, head, path)?
        .into_iter()
        .find(|known| known != path))
}

/// Whether `a` and `b` under `root` are one file on disk (a case- or
/// form-insensitive disk's two spellings of it).
fn same_file(root: &std::path::Path, a: &str, b: &str) -> bool {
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

/// Takes back a new briefing HTML `path` the agent wrote beside a person's
/// companion. When `head` holds it under another spelling the disk takes
/// for it, that file is put back as it was and the agent's `text` proposed
/// against it; a file of its own is removed and proposed as new. Nothing
/// the agent wrote is left for the sweep to take for the person's.
pub(super) fn take_back_new(
    vault: &VaultSession,
    history: &History,
    head: &Option<String>,
    id: &str,
    path: &str,
    text: &str,
    warnings: &mut Vec<String>,
) -> Result<(), Error> {
    let (Some(known), Some(oid)) = (other_spelling(history, head, path)?, head) else {
        return keep_aside(vault, id, path, text, warnings);
    };
    let Some(before) = history.read(oid, &known)? else {
        return keep_aside(vault, id, path, text, warnings);
    };
    if same_file(vault.root(), path, &known) {
        // Made again, so the disk keeps the person's spelling of its name.
        fs::remove_file(crate::vault_file(vault.root(), path)?)?;
        vault.write_unrecorded(&known, &before, None)?;
        let why = "The agent's change, kept aside: its companion is marked `owner: human`";
        proposals::propose_at(vault.root(), &known, text, Some(&before), why, BY, Some(id))?;
        warnings.push(format!(
            "{known}: kept as a proposal, its companion is the person's"
        ));
        return Ok(());
    }
    keep_aside(vault, id, path, text, warnings)
}

/// Takes back the briefing HTML `path` a run made beside a person's
/// companion, and keeps the agent's `text` as a proposal of run `id`.
fn keep_aside(
    vault: &VaultSession,
    id: &str,
    path: &str,
    text: &str,
    warnings: &mut Vec<String>,
) -> Result<(), Error> {
    fs::remove_file(crate::vault_file(vault.root(), path)?)?;
    let why = "The agent's briefing, kept aside: its companion is marked `owner: human`";
    proposals::propose_at(vault.root(), path, text, None, why, BY, Some(id))?;
    warnings.push(format!(
        "{path}: kept as a proposal, its companion is the person's"
    ));
    Ok(())
}
