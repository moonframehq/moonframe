//! Briefings in the wiki loop (VAULT.md section 9): where a `brief` run's
//! briefing (or a lint run's report) goes, and a briefing's HTML belonging
//! with its companion note: when the companion is a person's (`owner:
//! human`), a run's change to the HTML is theirs to accept, as for any page
//! of theirs.

use {
    super::{super::session::VaultSession, BY, spelling::Spellings},
    crate::{Error, History, briefing, proposals, wiki},
    std::fs,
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

/// Whether the briefing HTML `path` is a person's: a companion beside it
/// says `owner: human` as of `head`. The companion is matched as the disk
/// pairs files, in any case and Unicode form (`B.html` with `b.md`), by
/// the file its name opens. A history that cannot be read fails the run,
/// never passes the check.
pub(super) fn theirs(
    history: &History,
    head: &Option<String>,
    spellings: Option<&mut Spellings<'_>>,
    path: &str,
) -> Result<bool, Error> {
    let (Some(companion), Some(head), Some(spellings)) =
        (briefing::companion_of_any(path), head, spellings)
    else {
        return Ok(false);
    };
    for candidate in spellings.of(&companion) {
        if history
            .read(head, &candidate)?
            .is_some_and(|text| wiki::owned_by_human(&text))
        {
            return Ok(true);
        }
    }
    Ok(false)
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
