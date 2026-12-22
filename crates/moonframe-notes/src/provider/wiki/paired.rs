//! A briefing's HTML belongs with its companion note (VAULT.md section 9):
//! when the companion is a person's (`owner: human`), a run's change to the
//! HTML is theirs to accept, as for any page of theirs.

use {
    super::{super::session::VaultSession, BY},
    crate::{Error, History, briefing, proposals, wiki},
    std::fs,
};

/// Whether the briefing HTML `path` is a person's: a companion beside it
/// says `owner: human` as of `head`. The companion's name is matched in any
/// case, as a case-insensitive disk pairs `B.html` with `b.md`.
pub(super) fn theirs(
    vault: &VaultSession,
    history: &History,
    head: &Option<String>,
    path: &str,
) -> Result<bool, Error> {
    let (Some(companion), Some(head)) = (briefing::companion_of(path), head) else {
        return Ok(false);
    };
    let (folder, name) = companion.rsplit_once('/').unwrap_or(("", &companion));
    let mut names = vec![companion.clone()];
    if let Ok(entries) = fs::read_dir(vault.root().join(folder)) {
        for entry in entries.flatten() {
            let found = entry.file_name().to_string_lossy().into_owned();
            if found != name && found.to_lowercase() == name.to_lowercase() {
                names.push(format!("{folder}/{found}"));
            }
        }
    }
    for candidate in names {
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
