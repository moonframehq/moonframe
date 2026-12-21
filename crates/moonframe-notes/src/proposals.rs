//! Proposed edits: an agent's change to a note it does not own (VAULT.md,
//! section 3), kept aside until the person accepts or rejects it. The note
//! itself is never touched until then.
//!
//! Each proposal is one JSON file in `.commonplace/proposals/`, named by
//! its ULID, holding the note's text it started from and the text the
//! agent wants. Accepting writes that text as an edit from the starting
//! text, so changes made to the note since are merged, never overwritten.

use {
    crate::{Error, STATE, Vault, text, vault_file},
    serde::{Deserialize, Serialize},
    std::{fs, path::PathBuf},
};

/// The folder in `.commonplace/` holding pending proposals.
const FOLDER: &str = "proposals";

/// One proposed change of a note.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Proposal {
    pub id: String,
    pub path: String,
    /// Why the agent proposes it, in a line or two.
    pub reason: String,
    /// Who proposed it (an actor key, `assistant`).
    pub by: String,
    /// When, as an RFC 3339 time.
    pub created: String,
    /// The note's text the change starts from; `None` for a new note.
    pub base: Option<String>,
    /// The text the agent proposes for the whole note.
    pub text: String,
}

impl Vault {
    fn proposals_dir(&self) -> PathBuf {
        self.root().join(STATE).join(FOLDER)
    }

    fn proposal_file(&self, id: &str) -> Result<PathBuf, Error> {
        if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(Error::Invalid(format!("no proposal {id:?}")));
        }
        Ok(self.proposals_dir().join(format!("{id}.json")))
    }

    /// Keeps `text` as a proposed change of the note at `path` (which may
    /// not exist yet), starting from `base`, and returns it. The note is
    /// left as it is.
    pub fn propose(
        &self,
        path: &str,
        text: &str,
        base: Option<&str>,
        reason: &str,
        by: &str,
    ) -> Result<Proposal, Error> {
        vault_file(self.root(), path)?;
        let proposal = Proposal {
            id: text::ulid(),
            path: path.to_string(),
            reason: reason.trim().to_string(),
            by: by.to_string(),
            created: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            base: base.map(str::to_string),
            text: text.to_string(),
        };
        let dir = self.proposals_dir();
        fs::create_dir_all(&dir)?;
        let json = serde_json::to_string_pretty(&proposal)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        crate::write::atomic_write(&self.proposal_file(&proposal.id)?, json.as_bytes())?;
        Ok(proposal)
    }

    /// Every pending proposal, oldest first.
    pub fn proposals(&self) -> Result<Vec<Proposal>, Error> {
        let entries = match fs::read_dir(self.proposals_dir()) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut out: Vec<Proposal> = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
            .filter_map(|entry| fs::read_to_string(entry.path()).ok())
            .filter_map(|json| serde_json::from_str(&json).ok())
            .collect();
        // ULIDs sort by time.
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    /// The pending proposal `id`.
    pub fn proposal(&self, id: &str) -> Result<Proposal, Error> {
        let file = self.proposal_file(id)?;
        let json = match fs::read_to_string(&file) {
            Ok(json) => json,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::NotFound(format!("proposal {id}")));
            },
            Err(error) => return Err(error.into()),
        };
        serde_json::from_str(&json).map_err(|error| Error::Invalid(error.to_string()))
    }

    /// Drops the proposal `id` without applying it.
    pub fn reject_proposal(&self, id: &str) -> Result<Proposal, Error> {
        let proposal = self.proposal(id)?;
        fs::remove_file(self.proposal_file(id)?)?;
        Ok(proposal)
    }

    /// Applies the proposal `id` as the person's edit, merged with what
    /// changed in the note since it was proposed, and drops it.
    pub fn accept_proposal(&mut self, id: &str, stamp: &str) -> Result<crate::Saved, Error> {
        let proposal = self.proposal(id)?;
        let exists = vault_file(self.root(), &proposal.path)?.is_file();
        let saved = match (&proposal.base, exists) {
            (None, false) => {
                let text = self.create(&proposal.path, &proposal.text)?;
                crate::Saved::Written {
                    hash: text::digest(&text),
                }
            },
            (None, true) => {
                return Err(Error::Exists(proposal.path));
            },
            (Some(base), _) => {
                #[cfg(feature = "history")]
                {
                    let message = format!("Accept proposal for {}", text::stem(&proposal.path));
                    self.write_as(
                        &proposal.path,
                        &proposal.text,
                        Some(base),
                        stamp,
                        crate::Actor::You,
                        &message,
                    )?
                }
                #[cfg(not(feature = "history"))]
                {
                    self.write(&proposal.path, &proposal.text, Some(base), stamp)?
                }
            },
        };
        fs::remove_file(self.proposal_file(id)?)?;
        Ok(saved)
    }
}
