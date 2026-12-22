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
    let (Some(companion), Some(head)) = (briefing::companion_of(path), head) else {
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

/// Whether `head` holds `path` under another spelling the disk takes for
/// it: then the file is no new one to delete.
pub(super) fn held_as_other(
    history: &History,
    head: &Option<String>,
    path: &str,
) -> Result<bool, Error> {
    let Some(head) = head else {
        return Ok(false);
    };
    Ok(spellings(history, head, path)?
        .iter()
        .any(|known| known != path))
}

/// Takes back the briefing HTML `path` a run made beside a person's
/// companion, and keeps the agent's `text` as a proposal of run `id`.
pub(super) fn keep_aside(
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
