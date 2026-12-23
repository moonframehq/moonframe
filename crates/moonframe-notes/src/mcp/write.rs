//! The server's two ways to change the vault: `write` for the agent's own
//! notes, `propose_edit` for the person's.

use {
    super::{Args, Server},
    crate::{Actor, MAX_FILE, Owner, Saved, digest, parse, stem, vault_file},
    serde_json::{Value, json},
};

/// Whether the agent may write a note `owner` owns, one that `exists` or not.
pub(super) fn may_write(owner: Owner, exists: bool) -> bool {
    match owner {
        Owner::Llm => true,
        Owner::Source => !exists,
        Owner::Human => false,
    }
}

impl Server {
    /// The note at `path` on disk, if any, and who owns it: its folder's
    /// owner, or its frontmatter's `owner:`, except that a source stays a
    /// source whatever it says. Refused when `path` leads through a link,
    /// or names a note the index does not know by that spelling (another
    /// case on a case-insensitive disk, or one too large to index), whose
    /// history and locks could not be found.
    fn owned(&self, path: &str) -> Result<(Option<String>, Owner), String> {
        let root = self.vault.root();
        // Notes only: a briefing's HTML is its companion's, written in a
        // wiki run, where a person's companion keeps it theirs.
        if !crate::is_note(path) {
            return Err(format!(
                "{path} is not a note: only notes (.md) are written here"
            ));
        }
        vault_file(root, path).map_err(|e| e.to_string())?;
        crate::attachments::plain_path(root, path).map_err(|e| e.to_string())?;
        let by_folder = Owner::of_path(path);
        match self.vault.read(path) {
            Ok(text) => {
                let known = self.vault.index().info(path).map_err(|e| e.to_string())?;
                if known.is_none() {
                    return Err(format!(
                        "{path} is not a note the vault knows by that spelling: search for it and use its path"
                    ));
                }
                let owner = match by_folder {
                    Owner::Source => Owner::Source,
                    _ => parse(path, &text).owner,
                };
                Ok((Some(text), owner))
            },
            Err(crate::Error::NotFound(_)) => Ok((None, by_folder)),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Refuses to judge an edit of `path` when history does not hold it as
    /// it is on disk (`current`): its locks would then miss what the person
    /// wrote.
    fn recorded(&self, path: &str, current: &str) -> Result<(), String> {
        let Some(history) = self.vault.history() else {
            return Ok(());
        };
        let fail = |e: crate::Error| e.to_string();
        let recorded = match history.head_oid().map_err(fail)? {
            Some(head) if !history.log_path(path, 1, None).map_err(fail)?.is_empty() => {
                history.read(&head, path).map_err(fail)?
            },
            _ => None,
        };
        if recorded.as_deref() == Some(current) {
            Ok(())
        } else {
            Err(format!(
                "{path} is not in history as it is on disk, so whose text it is cannot be judged"
            ))
        }
    }

    /// The text an edit named by `hash` started from: the note as it is,
    /// or as this server last served it when it changed since.
    fn base(&self, path: &str, current: &str, hash: &str) -> Result<String, String> {
        if digest(current) == hash {
            return Ok(current.to_string());
        }
        self.served
            .get(path)
            .filter(|seen| digest(seen) == hash)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "{path} changed since that hash and its text is not known here: read it again"
                )
            })
    }

    pub(super) fn write(&mut self, args: &Args) -> Result<Value, String> {
        let (path, text) = (args.text("path")?, args.text("text")?);
        let append = args.flag("append");
        // External edits are recorded as the person's first, so the locks
        // judging this edit see them.
        self.vault.absorb_external().map_err(|e| e.to_string())?;
        let (current, owner) = self.owned(path)?;
        if !may_write(owner, current.is_some()) {
            return Err(match owner {
                Owner::Source => {
                    format!("{path} is a source: sources in raw/ never change once written")
                },
                _ => format!(
                    "{path} is the person's note: use propose_edit, they accept or reject it"
                ),
            });
        }
        if text.len() as u64 > MAX_FILE {
            return Err(format!("too large: a note holds at most {MAX_FILE} bytes"));
        }
        let message = args
            .optional("message")
            .map(|message| one_line(&message))
            // Never the message history's own first commit carries.
            .filter(|message| !message.is_empty() && message != crate::history::INITIAL_MESSAGE);
        let Some(current) = current else {
            let message = message.unwrap_or_else(|| format!("Create {}", stem(path)));
            let created = self
                .vault
                .create_committed(path, text, Actor::Assistant, &message)
                .map_err(|e| e.to_string())?;
            let hash = digest(&created);
            self.remember(path, &created);
            return Ok(json!({ "path": path, "saved": "created", "hash": hash }));
        };
        let (after, base) = if append {
            let mut after = current.clone();
            if !after.is_empty() && !after.ends_with('\n') {
                after.push('\n');
            }
            after.push_str(text);
            (after, current.clone())
        } else {
            let hash = args
                .text("hash")
                .map_err(|_| format!("{path} exists: read it and pass its `hash`, or `append`"))?;
            (text.to_string(), self.base(path, &current, hash)?)
        };
        // Judged as it would land: merged with what changed since `base`.
        let merged = (base != current)
            .then(|| crate::merge(&base, &after, &current))
            .flatten();
        let landing = merged.as_deref().unwrap_or(&after);
        if landing.len() as u64 > MAX_FILE {
            return Err(format!("too large: a note holds at most {MAX_FILE} bytes"));
        }
        self.recorded(path, &current)?;
        let locks = self.vault.node_locks(path).map_err(|e| e.to_string())?;
        locks
            .check_edit(path, &current, landing)
            .map_err(|e| format!("{e}: the person wrote that; propose_edit to change it"))?;
        let message = message.unwrap_or_else(|| format!("Edit {}", stem(path)));
        let stamp = chrono::Local::now().format("%Y-%m-%d %H%M").to_string();
        let saved = self
            .vault
            .write_as(
                path,
                &after,
                Some(&base),
                &stamp,
                Actor::Assistant,
                &message,
            )
            .map_err(|e| e.to_string())?;
        let disk = self.vault.read(path).map_err(|e| e.to_string())?;
        self.remember(path, &disk);
        let (status, copy) = match &saved {
            Saved::Written { .. } => ("written", None),
            Saved::Merged { .. } => ("merged", None),
            Saved::Conflict { copy, .. } => ("conflict", Some(copy.clone())),
            Saved::Unchanged { .. } => ("unchanged", None),
        };
        Ok(json!({ "path": path, "saved": status, "hash": digest(&disk), "conflict_copy": copy }))
    }

    pub(super) fn propose(&mut self, args: &Args) -> Result<Value, String> {
        let (path, text) = (args.text("path")?, args.text("text")?);
        let reason = args.text("reason")?;
        let (current, owner) = self.owned(path)?;
        match owner {
            // A page of yours holding the person's words is changed by
            // proposal where `write` refuses to rewrite them.
            Owner::Llm if current.is_some() => {},
            Owner::Llm => return Err(format!("{path} is new and yours: create it with write")),
            Owner::Source if current.is_some() => {
                return Err(format!("{path} is a source: sources in raw/ never change"));
            },
            Owner::Source => return Err(format!("{path} is new in raw/: add it with write")),
            Owner::Human => {},
        }
        // The text the proposal starts from must be what the agent read, so
        // accepting it later merges the person's edits made since.
        let base = match (&current, args.optional("hash")) {
            (Some(current), Some(hash)) => Some(self.base(path, current, &hash)?),
            (Some(_), None) => {
                return Err(format!("{path} exists: read it and pass its `hash`"));
            },
            (None, _) => None,
        };
        if base.as_deref() == Some(text) {
            return Err("the proposed text is the note's own: nothing to propose".into());
        }
        let proposal = self
            .vault
            .propose(
                path,
                text,
                base.as_deref(),
                reason,
                Actor::Assistant.key(),
                args.optional("run").as_deref(),
            )
            .map_err(|e| e.to_string())?;
        Ok(json!({
            "id": proposal.id,
            "run": proposal.run,
            "path": proposal.path,
            "status": "proposed: the note is unchanged until the person accepts it",
        }))
    }
}

/// An agent's commit message as one plain line of at most 120 characters,
/// so it cannot add trailers (such as the one marking a move) or forge
/// another commit's look.
fn one_line(message: &str) -> String {
    let flat: String = message
        .chars()
        .map(|c| {
            if c.is_control() {
                ' '
            } else {
                c
            }
        })
        .take(120)
        .collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ")
}
