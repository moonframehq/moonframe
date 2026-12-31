//! Only the Settings page can opt into signing. Agents can request one
//! signature at a time and have to be in scope both times they ask.

use {
    super::{
        Chat, Env, Question, Value,
        changes::Changes,
        chats,
        consent::{Body, Gate, rows},
        given_to, json, new_id,
    },
    crate::{GpgKey, agents::Tell, gpg, signer::IDLE},
    base64::{
        Engine as _,
        engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    },
    sha2::{Digest as _, Sha256},
    std::time::{Duration, Instant},
};

/// Most commits awaiting review, one a chat: a chat that keeps asking holds
/// its own place, not the others'.
const MAX_PENDING: usize = 4;

pub(super) struct Grant {
    chat: Chat,
    fingerprint: String,
    token: String,
    issued: Instant,
}

/// A request token permits submission only. The provider retains the
/// immutable bytes until a decision from the native dialog.
pub(super) struct Pending {
    pub(super) id: u64,
    grant: Grant,
    data: Vec<u8>,
    changes: Changes,
    submitted: Instant,
    tell: Tell<String>,
}

impl Pending {
    pub(super) fn left(&self) -> Duration {
        gpg::REVIEW
            .saturating_sub(self.submitted.elapsed())
            .min(IDLE.saturating_sub(self.grant.issued.elapsed()))
    }

    fn review(&self) -> Question {
        let chat = &self.grant.chat;
        let folder = chat
            .folder
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        use std::fmt::Write as _;
        let mut digest = String::new();
        for byte in Sha256::digest(&self.data) {
            let _ = write!(digest, "{byte:02x}");
        }
        let mut text = rows(
            format!(
                "Agent  {:?}\nChat folder  {folder:?}\nKey  {}\nSHA-256  {digest}",
                chat.agent, self.grant.fingerprint
            )
            .as_bytes(),
        );
        text.extend(self.changes.rows());
        text.push(format!("Unsigned commit   {} bytes", self.data.len()));
        text.extend(rows(&self.data));
        Question {
            title: "Review Git commit",
            action: "Sign this commit",
            note: "Any program in this chat can request a signature for any repository. Check the changed files, tree and parents. Line endings and non-ASCII bytes are escaped.",
            body: Body::Commit {
                id: self.id,
                rows: text,
            },
        }
    }
}

impl Env {
    fn eligible(chat: &Chat) -> Result<(), String> {
        if chat.signing_birth.is_none()
            || chat.signing_birth != crate::signing_birth(chat.pid)
            || chats::running(chat.pid).as_ref() != Some(chat)
        {
            return Err("Only a new active chat with the signing tool may request a commit".into());
        }
        Ok(())
    }

    fn signing_key(&mut self, chat: &Chat) -> Result<GpgKey, String> {
        Self::eligible(chat)?;
        if self.keep.as_ref().is_none_or(|keep| !keep.keyring()) {
            return Err("Signing requires the system keyring".into());
        }
        self.refresh();
        if let Some(error) = self.unread.as_ref().or(self.unsaved.as_ref()) {
            return Err(error.clone());
        }
        given_to(&self.vars, chat.folder.as_deref(), Some(&chat.agent), |vars| {
            vars.iter().find_map(|var| var.gpg.clone())
        }).ok_or_else(|| "No agent signing key is enabled for this chat. The user can set one up in Settings, Security.".into())
    }

    pub(super) fn grant(&mut self, chat: &Chat) -> Result<String, String> {
        let _turn = self.turn()?;
        let key = self.signing_key(chat)?;
        let path = self.listens.as_ref().ok_or("Signing unavailable")?.path();
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let token = URL_SAFE_NO_PAD.encode(bytes);
        let text = gpg::instructions(&key, &token, path, &exe);
        self.grants
            .retain(|g| g.chat.pid != chat.pid && g.issued.elapsed() < IDLE);
        self.grants.push(Grant {
            chat: chat.clone(),
            fingerprint: key.fingerprint,
            token,
            issued: Instant::now(),
        });
        Ok(text)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn expire_grants(&mut self) {
        for grant in &mut self.grants {
            grant.issued -= IDLE;
        }
    }

    pub(super) fn submit_commit(
        &mut self,
        chat: &Chat,
        request: &Value,
        tell: Tell<String>,
    ) -> Result<(), String> {
        let expired = "Call gpg_key again for this commit";
        let at = self
            .grants
            .iter()
            .position(|g| &g.chat == chat && request["token"] == g.token)
            .ok_or(expired)?;
        let grant = self.grants.swap_remove(at);
        let _turn = self.turn()?;
        let key = self.signing_key(chat)?;
        if grant.issued.elapsed() >= IDLE
            || grant.fingerprint != key.fingerprint
            || request["fingerprint"] != key.fingerprint
        {
            return Err(expired.into());
        }
        let data = STANDARD
            .decode(request["sign_commit"].as_str().ok_or("Missing commit")?)
            .map_err(|_| "Invalid commit")?;
        if !gpg::commit(&data, &key.email) {
            return Err(
                "Expected an unsigned Git commit with the signing key's committer email".into(),
            );
        }
        if self.pending.iter().any(|p| p.grant.chat.pid == chat.pid) {
            return Err(
                "A commit of this chat is already awaiting review in Settings, Security".into(),
            );
        }
        if self.pending.len() >= MAX_PENDING {
            return Err("Too many commits are awaiting review in Settings, Security".into());
        }
        let (tree, parents) = gpg::objects(&data).ok_or("Invalid commit")?;
        self.pending.push(Pending {
            id: new_id()?,
            grant,
            changes: Changes::read(chat.folder.clone(), tree, parents),
            data,
            submitted: Instant::now(),
            tell,
        });
        Ok(())
    }

    /// The commit `id`, while it can still be approved.
    fn awaiting(&self, id: u64) -> Option<&Pending> {
        self.pending
            .iter()
            .find(|p| p.id == id && !p.left().is_zero())
    }

    pub(super) fn awaits(&self, id: u64) -> bool {
        self.awaiting(id).is_some()
    }

    pub(super) fn review_commit(&self, id: u64, gate: &mut Gate) {
        if let Some(pending) = self.awaiting(id) {
            let _ = gate.check(pending.review());
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn expire_commits(&mut self) {
        for pending in &mut self.pending {
            pending.submitted -= gpg::REVIEW;
        }
    }

    fn take_commit(&mut self, id: u64) -> Option<Pending> {
        let at = self.pending.iter().position(|p| p.id == id)?;
        Some(self.pending.remove(at))
    }

    pub(super) fn decline_commit(&mut self, id: u64) {
        if let Some(pending) = self.take_commit(id) {
            let _ = pending.tell.send(Err("Commit declined".into()));
        }
    }

    /// Signs what the user approved; the error to show when it can't.
    pub(super) fn sign_commit(&mut self, id: u64) -> Option<Value> {
        let pending = self.take_commit(id)?;
        let result = self.approved(&pending);
        let failed = result.as_ref().err().map(|error| json!({"error":error}));
        let _ = pending.tell.send(result);
        failed
    }

    fn approved(&mut self, pending: &Pending) -> Result<String, String> {
        let _turn = self.turn()?;
        let key = self.signing_key(&pending.grant.chat)?;
        if key.fingerprint != pending.grant.fingerprint || pending.left().is_zero() {
            return Err("The commit request expired or the signing key changed".into());
        }
        let keep = self.keep.as_ref().ok_or("No keyring")?;
        let kept = keep
            .private(&key.name())?
            .ok_or("Missing agent signing key")?;
        // Both refresh and private key retrieval can wait for an unlock.
        Self::eligible(&pending.grant.chat)?;
        if pending.left().is_zero() {
            return Err("The commit request expired".into());
        }
        key.sign(&kept, &pending.data)
    }

    pub(super) fn expire_review(&mut self) {
        self.pending.retain(|pending| {
            if !pending.left().is_zero() {
                return true;
            }
            let _ = pending.tell.send(Err("Commit approval timed out".into()));
            false
        });
    }

    pub(super) fn cancel_signing(&mut self) {
        self.grants.clear();
        for pending in self.pending.drain(..) {
            let _ = pending.tell.send(Err("Signing settings changed".into()));
        }
    }
}
