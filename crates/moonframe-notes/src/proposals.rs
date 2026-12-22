//! Proposed edits: an agent's change to a note it may not write (VAULT.md,
//! section 3), kept aside until the person accepts or rejects it. The note
//! itself is never touched until then.
//!
//! Each proposed change is one JSON file in `.commonplace/proposals/`, named
//! by its ULID: `proposals/<id>.json`, or `proposals/<run>/<id>.json` when
//! an agent run made it, so a run's changes are reviewed together. It holds
//! the note's text it started from and the text proposed. Accepting writes
//! that text as an edit from the starting text, so changes made to the note
//! since are merged, never overwritten.

use {
    crate::{Error, STATE, Saved, Vault, text, vault_file},
    serde::{Deserialize, Serialize},
    std::{
        fs,
        path::{Path, PathBuf},
    },
};

/// The longest reason a proposal may give.
const MAX_REASON: usize = 4096;

/// The folder in `.commonplace/` holding pending proposals.
const FOLDER: &str = "proposals";

/// One proposed change of a note.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Proposal {
    pub id: String,
    /// The agent run that made it, grouping it with the run's other changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    pub path: String,
    /// Why it is proposed, in a line or two.
    pub reason: String,
    /// Who proposed it: an actor key, `assistant`.
    pub by: String,
    /// When, as an RFC 3339 time.
    pub created: String,
    /// The note's text the change starts from; `None` for a new note.
    pub base: Option<String>,
    /// The text proposed for the whole note.
    pub text: String,
}

/// An id or run name as a file name: letters, digits, `-` and `_`.
fn safe(name: &str) -> Result<&str, Error> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(name)
    } else {
        Err(Error::Invalid(format!(
            "{name:?} is not a proposal id or run"
        )))
    }
}

fn read_proposal(file: &Path) -> Option<Proposal> {
    // A valid proposal holds two notes' text at most (JSON-escaped, up to
    // six bytes a character) and a reason: a larger file was not made here.
    let most = (2 * crate::MAX_FILE + MAX_REASON as u64) * 6 + 4096;
    if fs::metadata(file).ok()?.len() > most {
        return None;
    }
    let proposal: Proposal = serde_json::from_str(&fs::read_to_string(file).ok()?).ok()?;
    let fits = |text: &str| text.len() as u64 <= crate::MAX_FILE;
    (fits(&proposal.text)
        && proposal.base.as_deref().is_none_or(fits)
        && proposal.reason.len() <= MAX_REASON)
        .then_some(proposal)
}

/// The proposals in `dir` (not its subfolders).
fn read_folder(dir: &Path, out: &mut Vec<(PathBuf, Proposal)>) -> Result<(), Error> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for entry in entries.filter_map(Result::ok) {
        let file = entry.path();
        let is_json = entry.file_type().is_ok_and(|kind| kind.is_file())
            && file.extension().is_some_and(|ext| ext == "json");
        if let Some(proposal) = is_json.then(|| read_proposal(&file)).flatten() {
            out.push((file, proposal));
        }
    }
    Ok(())
}

/// The folder of pending proposals in the vault at `root`.
fn proposals_dir(root: &Path) -> PathBuf {
    root.join(STATE).join(FOLDER)
}

/// Refuses when `.commonplace`, its `proposals` folder or run `run`'s
/// folder is anything but a plain folder: a link could lead out of the
/// vault, taking a note's text with it.
fn plain_folders(root: &Path, run: Option<&str>) -> Result<(), Error> {
    let mut at = root.join(STATE);
    let mut parts = vec![FOLDER];
    parts.extend(run);
    for (n, part) in std::iter::once("").chain(parts).enumerate() {
        if n > 0 {
            at.push(part);
        }
        match fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
                return Err(Error::Invalid(format!(
                    "{} is not a plain folder",
                    at.display()
                )));
            },
            Ok(_) => {},
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// Every pending proposal in the vault at `root` with its file, `run`'s
/// only when given, oldest first. The app's own session (which is no
/// [`Vault`]) reads and applies them through this and [`propose_at`].
pub(crate) fn proposal_files(
    root: &Path,
    run: Option<&str>,
) -> Result<Vec<(PathBuf, Proposal)>, Error> {
    let dir = proposals_dir(root);
    let mut out = Vec::new();
    plain_folders(root, run.map(safe).transpose()?)?;
    match run {
        Some(run) => read_folder(&dir.join(safe(run)?), &mut out)?,
        None => {
            read_folder(&dir, &mut out)?;
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.filter_map(Result::ok) {
                    // `file_type` does not follow links: a linked run is skipped.
                    if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                        read_folder(&entry.path(), &mut out)?;
                    }
                }
            }
        },
    }
    // ULIDs sort by time.
    out.sort_by(|a, b| a.1.id.cmp(&b.1.id));
    Ok(out)
}

/// [`Vault::propose`] for the vault at `root`.
pub(crate) fn propose_at(
    root: &Path,
    path: &str,
    text: &str,
    base: Option<&str>,
    reason: &str,
    by: &str,
    run: Option<&str>,
) -> Result<Proposal, Error> {
    vault_file(root, path)?;
    if text.len() as u64 > crate::MAX_FILE {
        return Err(Error::Invalid(format!(
            "the text proposed for {path} is larger than a note may be ({} bytes)",
            crate::MAX_FILE
        )));
    }
    let run = run.map(safe).transpose()?;
    let proposal = Proposal {
        id: text::ulid(),
        run: run.map(str::to_string),
        path: path.to_string(),
        reason: shortened(reason.trim()),
        by: by.to_string(),
        created: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        base: base.map(str::to_string),
        text: text.to_string(),
    };
    let dir = match run {
        Some(run) => proposals_dir(root).join(run),
        None => proposals_dir(root),
    };
    plain_folders(root, run)?;
    fs::create_dir_all(&dir)?;
    // Made just now: checked again, against a link put in its place.
    plain_folders(root, run)?;
    let json = serde_json::to_string_pretty(&proposal)
        .map_err(|error| Error::Invalid(error.to_string()))?;
    crate::write::atomic_write(&dir.join(format!("{}.json", proposal.id)), json.as_bytes())?;
    Ok(proposal)
}

impl Vault {
    fn proposal_files(&self, run: Option<&str>) -> Result<Vec<(PathBuf, Proposal)>, Error> {
        proposal_files(self.root(), run)
    }

    /// Keeps `text` as a proposed change of the note at `path` (which may
    /// not exist yet), starting from `base`, by actor `by`, in agent run
    /// `run` when given, and returns it. The note is left as it is.
    pub fn propose(
        &self,
        path: &str,
        text: &str,
        base: Option<&str>,
        reason: &str,
        by: &str,
        run: Option<&str>,
    ) -> Result<Proposal, Error> {
        propose_at(self.root(), path, text, base, reason, by, run)
    }

    /// Pending proposals, oldest first: run `run`'s only, or all.
    pub fn proposals(&self, run: Option<&str>) -> Result<Vec<Proposal>, Error> {
        Ok(self
            .proposal_files(run)?
            .into_iter()
            .map(|(_, proposal)| proposal)
            .collect())
    }

    /// The pending proposal `id`, with its file.
    fn find_proposal(&self, id: &str) -> Result<(PathBuf, Proposal), Error> {
        let id = safe(id)?;
        self.proposal_files(None)?
            .into_iter()
            .find(|(_, proposal)| proposal.id == id)
            .ok_or_else(|| Error::NotFound(format!("proposal {id}")))
    }

    /// Drops the proposal `id` without applying it.
    pub fn reject_proposal(&self, id: &str) -> Result<Proposal, Error> {
        let (file, proposal) = self.find_proposal(id)?;
        remove(&file)?;
        Ok(proposal)
    }

    /// Drops every proposal of run `run` without applying them.
    pub fn reject_run(&self, run: &str) -> Result<Vec<Proposal>, Error> {
        let files = self.proposal_files(Some(run))?;
        for (file, _) in &files {
            remove(file)?;
        }
        Ok(files.into_iter().map(|(_, proposal)| proposal).collect())
    }

    /// Applies the proposal `id` as the person's edit, merged with what
    /// changed in the note since it was proposed, and drops it.
    pub fn accept_proposal(&mut self, id: &str, stamp: &str) -> Result<Saved, Error> {
        let (file, proposal) = self.find_proposal(id)?;
        let saved = self.apply(&proposal, stamp)?;
        remove(&file)?;
        Ok(saved)
    }

    /// Applies the proposals of run `run` whose ids are in `reviewed` (the
    /// ones the person saw), oldest first, as [`Vault::accept_proposal`]
    /// does. Any the run gained since stays pending, so nothing unseen is
    /// accepted. Stops at the first that fails, leaving it and the rest
    /// pending.
    pub fn accept_run(
        &mut self,
        run: &str,
        reviewed: &[&str],
        stamp: &str,
    ) -> Result<Vec<(String, Saved)>, Error> {
        let mut done = Vec::new();
        for (file, proposal) in self.proposal_files(Some(run))? {
            if !reviewed.contains(&proposal.id.as_str()) {
                continue;
            }
            let saved = self.apply(&proposal, stamp)?;
            remove(&file)?;
            done.push((proposal.path, saved));
        }
        Ok(done)
    }

    fn apply(&mut self, proposal: &Proposal, stamp: &str) -> Result<Saved, Error> {
        check_fits(self.root(), proposal)?;
        let exists = vault_file(self.root(), &proposal.path)?.is_file();
        match (&proposal.base, exists) {
            (None, false) => {
                let text = self.create(&proposal.path, &proposal.text)?;
                Ok(Saved::Written {
                    hash: text::digest(&text),
                })
            },
            (None, true) => Err(Error::Exists(proposal.path.clone())),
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
                    )
                }
                #[cfg(not(feature = "history"))]
                {
                    self.write(&proposal.path, &proposal.text, Some(base), stamp)
                }
            },
        }
    }
}

/// `reason` cut to [`MAX_REASON`] bytes at a character, marked as cut. A
/// reason the app generates (a lock's error quoting a long line) is kept
/// short rather than losing the proposal.
fn shortened(reason: &str) -> String {
    if reason.len() <= MAX_REASON {
        return reason.to_string();
    }
    let mut end = MAX_REASON - '…'.len_utf8();
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &reason[..end])
}

/// Refuses to accept `proposal` into the vault at `root` when the note it
/// would leave, merged with what changed since, is larger than a note may
/// be: the scan would leave it out of the index.
pub(crate) fn check_fits(root: &Path, proposal: &Proposal) -> Result<(), Error> {
    let landing_len = match (&proposal.base, crate::read_note(root, &proposal.path)) {
        (Some(base), Ok(current)) if current != *base => {
            crate::merge(base, &proposal.text, &current)
                .map_or(proposal.text.len(), |merged| merged.len())
        },
        _ => proposal.text.len(),
    };
    if landing_len as u64 > crate::MAX_FILE {
        return Err(Error::Invalid(format!(
            "accepting would make {} larger than a note may be ({} bytes)",
            proposal.path,
            crate::MAX_FILE
        )));
    }
    Ok(())
}

/// Removes a proposal's file, and its run's folder once empty.
pub(crate) fn remove(file: &Path) -> Result<(), Error> {
    fs::remove_file(file)?;
    if let Some(folder) = file.parent()
        && folder.file_name().is_some_and(|name| name != FOLDER)
    {
        // Fails while other proposals remain, as it should.
        let _ = fs::remove_dir(folder);
    }
    Ok(())
}
