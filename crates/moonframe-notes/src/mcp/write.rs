//! The server's two ways to change the vault: `write` for the agent's own
//! notes, `propose_edit` for the person's.

use {
    super::{Args, Server},
    crate::{Actor, Owner, Saved, digest, parse, stem, vault_file},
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
    /// owner, or its frontmatter's `owner:`.
    fn owned(&self, path: &str) -> Result<(Option<String>, Owner), String> {
        vault_file(self.vault.root(), path).map_err(|e| e.to_string())?;
        match self.vault.read(path) {
            Ok(text) => {
                let owner = parse(path, &text).owner;
                Ok((Some(text), owner))
            },
            Err(crate::Error::NotFound(_)) => Ok((None, Owner::of_path(path))),
            Err(e) => Err(e.to_string()),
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
        let Some(current) = current else {
            let created = self
                .vault
                .create_as(path, text, Actor::Assistant)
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
        let locks = self.vault.node_locks(path).map_err(|e| e.to_string())?;
        locks
            .check_edit(path, &current, landing)
            .map_err(|e| format!("{e}: the person wrote that; propose_edit to change it"))?;
        let message = args
            .optional("message")
            .unwrap_or_else(|| format!("Edit {}", stem(path)));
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
            Owner::Llm => return Err(format!("{path} is yours: change it with write")),
            Owner::Source if current.is_some() => {
                return Err(format!("{path} is a source: sources in raw/ never change"));
            },
            Owner::Source => return Err(format!("{path} is new in raw/: add it with write")),
            Owner::Human => {},
        }
        let base = match (&current, args.optional("hash")) {
            (Some(current), Some(hash)) => Some(self.base(path, current, &hash)?),
            (Some(current), None) => Some(current.clone()),
            (None, _) => None,
        };
        if base.as_deref() == Some(text) {
            return Err("the proposed text is the note's own: nothing to propose".into());
        }
        let proposal = self
            .vault
            .propose(path, text, base.as_deref(), reason, Actor::Assistant.key())
            .map_err(|e| e.to_string())?;
        Ok(json!({
            "id": proposal.id,
            "path": proposal.path,
            "status": "proposed: the note is unchanged until the person accepts it",
        }))
    }
}
