//! Every Gmail REST v1 server mutation, gated behind `&WriteAccess`.
//! Covers `users.messages.modify`, `trash`/`untrash`, `delete`,
//! `users.labels.create`/`patch`/`delete`, `users.drafts.*`, and flushing
//! Moonmail's durable local edit journals.
use {
    crate::{
        Error, WriteAccess,
        gmail_rest::{
            ALL_MAIL_ID, COST_MUTATION, COST_RAW, Client, DraftResource, GmailError, GmailLabel,
            Lane, MessageResource, Result, SendMessageResponse,
            client::{encode_segment, json_body},
            labels::{
                LABEL_INBOX, LABEL_STARRED, LABEL_TRASH, LABEL_UNREAD, is_system_label,
                translate_gmail_keyword,
            },
            types::encode_raw,
        },
        store::SyncStore,
    },
    moonmail_core::FolderChange,
    moonmail_store::{DeletionState, KeywordState, OperationState, TransferKind},
    reqwest::Method,
    serde_json::{Value, json},
};

impl Client {
    /// `users.messages.modify` — add and/or remove Gmail label IDs on a message.
    pub fn modify_message(
        &self,
        access: &WriteAccess,
        remote_id: &str,
        add_labels: &[&str],
        remove_labels: &[&str],
        lane: Lane,
    ) -> Result<MessageResource> {
        let mut body = serde_json::Map::new();
        if !add_labels.is_empty() {
            body.insert("addLabelIds".into(), json!(add_labels));
        }
        if !remove_labels.is_empty() {
            body.insert("removeLabelIds".into(), json!(remove_labels));
        }
        let suffix = format!("/messages/{}/modify", encode_segment(remote_id));
        let response = self.send_mutation(
            access,
            Method::POST,
            &suffix,
            &[],
            Some(&Value::Object(body)),
            lane,
            COST_MUTATION,
            true,
            &Self::dummy_stop,
        )?;
        json_body(response, 4 * 1024 * 1024)
    }

    /// `users.messages.trash` — move a message to Gmail Trash.
    pub fn trash_message(
        &self,
        access: &WriteAccess,
        remote_id: &str,
        lane: Lane,
    ) -> Result<MessageResource> {
        let suffix = format!("/messages/{}/trash", encode_segment(remote_id));
        let response = self.send_mutation(
            access,
            Method::POST,
            &suffix,
            &[],
            None,
            lane,
            COST_MUTATION,
            true,
            &Self::dummy_stop,
        )?;
        json_body(response, 4 * 1024 * 1024)
    }

    /// `users.messages.untrash` — restore a message from Gmail Trash.
    pub fn untrash_message(
        &self,
        access: &WriteAccess,
        remote_id: &str,
        lane: Lane,
    ) -> Result<MessageResource> {
        let suffix = format!("/messages/{}/untrash", encode_segment(remote_id));
        let response = self.send_mutation(
            access,
            Method::POST,
            &suffix,
            &[],
            None,
            lane,
            COST_MUTATION,
            true,
            &Self::dummy_stop,
        )?;
        json_body(response, 4 * 1024 * 1024)
    }

    /// `users.messages.delete` — permanently delete a message (irreversible).
    pub fn delete_message(&self, access: &WriteAccess, remote_id: &str, lane: Lane) -> Result<()> {
        let suffix = format!("/messages/{}", encode_segment(remote_id));
        self.send_mutation(
            access,
            Method::DELETE,
            &suffix,
            &[],
            None,
            lane,
            COST_MUTATION,
            false,
            &Self::dummy_stop,
        )?;
        Ok(())
    }

    /// `users.labels.create` — create a new user label.
    pub fn create_label(&self, access: &WriteAccess, name: &str, lane: Lane) -> Result<GmailLabel> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return Err(GmailError::Rejected);
        }
        let body = json!({
            "name": trimmed,
            "labelListVisibility": "labelShow",
            "messageListVisibility": "show",
        });
        let response = self.send_mutation(
            access,
            Method::POST,
            "/labels",
            &[],
            Some(&body),
            lane,
            COST_MUTATION,
            false,
            &Self::dummy_stop,
        )?;
        json_body(response, 1024 * 1024)
    }

    /// `users.labels.patch` — rename a user label. System labels are rejected.
    pub fn rename_label(
        &self,
        access: &WriteAccess,
        label_id: &str,
        new_name: &str,
        lane: Lane,
    ) -> Result<GmailLabel> {
        if is_system_label(label_id) {
            return Err(GmailError::Rejected);
        }
        let trimmed = new_name.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return Err(GmailError::Rejected);
        }
        let suffix = format!("/labels/{}", encode_segment(label_id));
        let body = json!({ "name": trimmed });
        let response = self.send_mutation(
            access,
            Method::PATCH,
            &suffix,
            &[],
            Some(&body),
            lane,
            COST_MUTATION,
            true,
            &Self::dummy_stop,
        )?;
        json_body(response, 1024 * 1024)
    }

    /// `users.labels.delete` — delete a user label. System labels are rejected.
    pub fn delete_label(&self, access: &WriteAccess, label_id: &str, lane: Lane) -> Result<()> {
        if is_system_label(label_id) {
            return Err(GmailError::Rejected);
        }
        let suffix = format!("/labels/{}", encode_segment(label_id));
        self.send_mutation(
            access,
            Method::DELETE,
            &suffix,
            &[],
            None,
            lane,
            COST_MUTATION,
            false,
            &Self::dummy_stop,
        )?;
        Ok(())
    }

    /// `users.drafts.create` — create a remote Gmail draft from raw RFC 5322 bytes.
    pub fn create_draft(
        &self,
        access: &WriteAccess,
        raw: &[u8],
        thread_id: Option<&str>,
        lane: Lane,
    ) -> Result<DraftResource> {
        let body = draft_payload(raw, thread_id);
        let response = self.send_mutation(
            access,
            Method::POST,
            "/drafts",
            &[],
            Some(&body),
            lane,
            COST_RAW,
            false,
            &Self::dummy_stop,
        )?;
        json_body(response, 4 * 1024 * 1024)
    }

    /// `users.drafts.update` — replace an existing remote Gmail draft.
    pub fn update_draft(
        &self,
        access: &WriteAccess,
        draft_id: &str,
        raw: &[u8],
        thread_id: Option<&str>,
        lane: Lane,
    ) -> Result<DraftResource> {
        let suffix = format!("/drafts/{}", encode_segment(draft_id));
        let body = draft_payload(raw, thread_id);
        let response = self.send_mutation(
            access,
            Method::PUT,
            &suffix,
            &[],
            Some(&body),
            lane,
            COST_RAW,
            true,
            &Self::dummy_stop,
        )?;
        json_body(response, 4 * 1024 * 1024)
    }

    /// `users.drafts.delete` — delete an existing remote Gmail draft.
    pub fn delete_draft(&self, access: &WriteAccess, draft_id: &str, lane: Lane) -> Result<()> {
        let suffix = format!("/drafts/{}", encode_segment(draft_id));
        self.send_mutation(
            access,
            Method::DELETE,
            &suffix,
            &[],
            None,
            lane,
            COST_MUTATION,
            false,
            &Self::dummy_stop,
        )?;
        Ok(())
    }

    /// `users.drafts.send` — send an existing remote Gmail draft.
    pub fn send_draft(
        &self,
        access: &WriteAccess,
        draft_id: &str,
        lane: Lane,
    ) -> Result<SendMessageResponse> {
        let body = json!({ "id": draft_id });
        let response = self.send_mutation(
            access,
            Method::POST,
            "/drafts/send",
            &[],
            Some(&body),
            lane,
            COST_RAW,
            false,
            &Self::dummy_stop,
        )?;
        json_body(response, 4 * 1024 * 1024)
    }

    // ---- Durable local journal flushing (invoked only with &WriteAccess) ----

    pub(crate) fn flush_edits(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        stop: &impl Fn() -> bool,
    ) -> crate::Result<()> {
        let boundary = || {
            if stop() {
                Err(Error::Cancelled)
            } else {
                Ok(())
            }
        };
        self.flush_flags(access, account, store, &boundary)?;
        self.flush_label_keywords(access, account, store, &boundary)?;
        self.flush_moves(access, account, store, &boundary)?;
        self.flush_folder_edits(access, account, store, &boundary, stop)?;
        self.flush_deletions(access, account, store, &boundary, stop)?;
        Ok(())
    }

    fn flush_flags(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        boundary: &impl Fn() -> crate::Result<()>,
    ) -> crate::Result<()> {
        let mut after = 0;
        loop {
            let flags = store.reader().gmail_rest_flags(account, after, 50)?;
            let Some(last) = flags.last() else {
                return Ok(());
            };
            after = last.id;
            boundary()?;
            let mut accepted = Vec::new();
            let mut failure = None;
            for flag in flags {
                boundary()?;
                let (add, remove): (Vec<&str>, Vec<&str>) = match (flag.kind.as_str(), flag.value) {
                    ("seen", true) => (vec![], vec![LABEL_UNREAD]),
                    ("seen", false) => (vec![LABEL_UNREAD], vec![]),
                    ("flagged", true) => (vec![LABEL_STARRED], vec![]),
                    ("flagged", false) => (vec![], vec![LABEL_STARRED]),
                    _ => {
                        accepted.push(flag);
                        continue;
                    },
                };
                match self.modify_message(access, &flag.remote, &add, &remove, Lane::Now) {
                    Ok(_) | Err(GmailError::NotFound) => accepted.push(flag),
                    Err(error) => {
                        failure.get_or_insert(error);
                    },
                }
            }
            if !accepted.is_empty() {
                store.write_low("acknowledge_gmail_rest_flags", move |archive| {
                    let refs: Vec<&_> = accepted.iter().collect();
                    archive.acknowledge_gmail_rest_flags(&refs)
                })?;
            }
            if let Some(error) = failure {
                return Err(error.into());
            }
        }
    }

    fn flush_label_keywords(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        boundary: &impl Fn() -> crate::Result<()>,
    ) -> crate::Result<()> {
        let labels = store.reader().gmail_rest_label_map(account)?;
        let mut after = 0;
        loop {
            let ops = store.reader().keyword_operations(account, after)?;
            if ops.is_empty() {
                return Ok(());
            }
            for op in ops {
                after = op.id;
                if op.state != KeywordState::Queued || op.epoch != 0 {
                    continue;
                }
                boundary()?;
                let op_id = op.id;
                if !store.reader().keyword_source_exists(op_id)? {
                    store.write_low("block_keyword", move |archive| {
                        archive.block_keyword(op_id, "Source membership disappeared")
                    })?;
                    continue;
                }
                let remote_id = store.reader().gmail_rest_remote(account, op.uid)?;
                let label_id = translate_gmail_keyword(&op.keyword).or_else(|| {
                    labels
                        .iter()
                        .find(|(remote, _, path)| remote == &op.keyword || path == &op.keyword)
                        .map(|(remote, ..)| remote.as_str())
                });
                let Some(label_id) = label_id else {
                    store.write_low("reject_keyword", move |archive| {
                        archive.reject_keyword(op_id, "Gmail label does not exist")
                    })?;
                    continue;
                };
                let result = if label_id == LABEL_TRASH {
                    if op.value {
                        self.trash_message(access, &remote_id, Lane::Now)
                    } else {
                        self.untrash_message(access, &remote_id, Lane::Now)
                    }
                } else if op.value {
                    self.modify_message(access, &remote_id, &[label_id], &[], Lane::Now)
                } else {
                    self.modify_message(access, &remote_id, &[], &[label_id], Lane::Now)
                };
                match result {
                    Ok(_) => {
                        store.write_low("acknowledge_keyword", move |archive| {
                            archive.acknowledge_keyword(op_id)
                        })?;
                    },
                    Err(GmailError::Rejected) => {
                        store.write_low("reject_keyword", move |archive| {
                            archive.reject_keyword(op_id, "Gmail rejected the label change")
                        })?;
                    },
                    Err(GmailError::NotFound) => {
                        store.write_low("block_keyword", move |archive| {
                            archive.block_keyword(op_id, "Message no longer exists on Gmail")
                        })?;
                    },
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }

    fn flush_moves(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        boundary: &impl Fn() -> crate::Result<()>,
    ) -> crate::Result<()> {
        let labels = store.reader().gmail_rest_label_map(account)?;
        for op in store.reader().pending_moves(account)? {
            boundary()?;
            if op.epoch != 0 {
                continue;
            }
            let op_id = op.id;
            let find = |id| {
                labels
                    .iter()
                    .find(|(_, local, _)| *local == id)
                    .map(|(remote, ..)| remote.as_str())
            };
            let (Some(source), Some(dest)) = (find(op.source_id), find(op.destination_id)) else {
                store.write_low("fail_queued_move", move |archive| {
                    archive.fail_queued_move(op_id, "Gmail label disappeared")
                })?;
                continue;
            };
            let remote_id = store.reader().gmail_rest_remote(account, op.uid)?;
            if !store.write_low("claim_move", move |archive| archive.claim_move(op_id))? {
                continue;
            }
            let outcome = if dest == LABEL_TRASH {
                self.trash_message(access, &remote_id, Lane::Now)
                    .map(|_| ())
            } else if source == LABEL_TRASH {
                self.untrash_message(access, &remote_id, Lane::Now)
                    .and_then(|_| {
                        if dest == ALL_MAIL_ID {
                            Ok(())
                        } else {
                            self.modify_message(access, &remote_id, &[dest], &[], Lane::Now)
                                .map(|_| ())
                        }
                    })
            } else {
                let mut add = Vec::new();
                let mut remove = Vec::new();
                if dest != ALL_MAIL_ID {
                    add.push(dest);
                }
                if op.kind == TransferKind::Move && source != dest && source != ALL_MAIL_ID {
                    remove.push(source);
                } else if op.kind == TransferKind::Move && dest == ALL_MAIL_ID {
                    remove.push(LABEL_INBOX);
                }
                if add.is_empty() && remove.is_empty() {
                    Ok(())
                } else {
                    self.modify_message(access, &remote_id, &add, &remove, Lane::Now)
                        .map(|_| ())
                }
            };
            let (state, detail) = operation_result(&outcome);
            store.write_low("finish_move", move |archive| {
                archive.finish_move(op_id, state, detail)
            })?;
            outcome?;
        }
        Ok(())
    }

    fn flush_folder_edits(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        boundary: &impl Fn() -> crate::Result<()>,
        stop: &impl Fn() -> bool,
    ) -> crate::Result<()> {
        let Some(op) = store.reader().pending_folder_edit(account)? else {
            return Ok(());
        };
        boundary()?;
        let labels = store.reader().gmail_rest_label_map(account)?;
        let by_path = |path: &str| {
            labels
                .iter()
                .find(|(_, _, p)| p == path)
                .map(|(remote, ..)| remote.as_str())
        };
        let op_id = op.id;
        if op
            .members
            .iter()
            .any(|m| m.epoch != 0 || !labels.iter().any(|(_, id, p)| *id == m.id && *p == m.name))
        {
            store.write_low("fail_folder_edit", move |archive| {
                archive.fail_folder_edit(op_id, "Label changed since queuing")
            })?;
            return Ok(());
        }
        if !store.write_low("claim_folder_edit", move |archive| {
            archive.claim_folder_edit(op_id)
        })? {
            return Ok(());
        }
        let outcome = match &op.change {
            FolderChange::Create { name } => self.create_label(access, name, Lane::Now).map(|_| ()),
            FolderChange::Rename {
                source,
                destination,
            } => match by_path(source) {
                Some(root_id) => {
                    let mut result = self
                        .rename_label(access, root_id, destination, Lane::Now)
                        .map(|_| ());
                    if result.is_ok() {
                        for child in op.members.iter().skip(1) {
                            if let Some(suffix) = child.name.strip_prefix(source.as_str())
                                && let Some(child_id) = by_path(&child.name)
                            {
                                let renamed = format!("{destination}{suffix}");
                                result = self
                                    .rename_label(access, child_id, &renamed, Lane::Now)
                                    .map(|_| ());
                                if result.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    result
                },
                None => Err(GmailError::NotFound),
            },
            FolderChange::Delete { name } => match by_path(name) {
                Some(id) => self.delete_label(access, id, Lane::Now),
                None => Err(GmailError::NotFound),
            },
        };
        let (state, detail) = operation_result(&outcome);
        store.write_low("finish_folder_edit", move |archive| {
            archive.finish_folder_edit(&op, state, detail)
        })?;
        outcome?;
        self.refresh_labels(account, store, Lane::Now, stop)?;
        Ok(())
    }

    fn flush_deletions(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        boundary: &impl Fn() -> crate::Result<()>,
        stop: &impl Fn() -> bool,
    ) -> crate::Result<()> {
        loop {
            boundary()?;
            let page = store.reader().gmail_rest_deletions(account, 50)?;
            if page.is_empty() {
                return Ok(());
            }
            for op in page {
                boundary()?;
                let op_id = op.id;
                let role = moonmail_core::MailboxRole::parse(&op.role);
                let mapped = role.and_then(|r| store.reader().role_mailbox(account, r).ok());
                if mapped.is_none() || mapped != op.mailbox {
                    if store
                        .write_low("claim_expunge", move |archive| archive.claim_expunge(op_id))?
                    {
                        store.write_low("finish_expunge", move |archive| {
                            archive.finish_expunge(op_id, DeletionState::Stale)
                        })?;
                    }
                    continue;
                }
                // Confirm the message still carries the confirmed Trash/Spam label on
                // Gmail before claiming and issuing irreversible `users.messages.delete`.
                // Keeping untouched rows `queued` ensures a cancel or transient failure
                // never strands remaining operations in `unknown`.
                match self.get_message_metadata(&op.remote_id, Lane::Now, stop) {
                    Ok(remote_msg) => {
                        if !remote_msg.label_ids.iter().any(|l| l == &op.label) {
                            if store.write_low("claim_expunge", move |archive| {
                                archive.claim_expunge(op_id)
                            })? {
                                store.write_low("finish_expunge", move |archive| {
                                    archive.finish_expunge(op_id, DeletionState::Stale)
                                })?;
                            }
                            continue;
                        }
                    },
                    Err(GmailError::NotFound) => {
                        if store.write_low("claim_expunge", move |archive| {
                            archive.claim_expunge(op_id)
                        })? {
                            store.write_low("finish_expunge", move |archive| {
                                archive.finish_expunge(op_id, DeletionState::Done)
                            })?;
                        }
                        continue;
                    },
                    Err(error) => return Err(error.into()),
                }
                if !store.write_low("claim_expunge", move |archive| archive.claim_expunge(op_id))? {
                    continue;
                }
                match self.delete_message(access, &op.remote_id, Lane::Now) {
                    Ok(()) | Err(GmailError::NotFound) => {
                        store.write_low("finish_expunge", move |archive| {
                            archive.finish_expunge(op_id, DeletionState::Done)
                        })?;
                    },
                    Err(GmailError::Rejected) => {
                        store.write_low("finish_expunge", move |archive| {
                            archive.finish_expunge(op_id, DeletionState::Unsupported)
                        })?;
                    },
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
}

fn draft_payload(raw: &[u8], thread_id: Option<&str>) -> Value {
    let mut message = serde_json::Map::new();
    message.insert("raw".into(), json!(encode_raw(raw)));
    if let Some(tid) = thread_id.filter(|t| !t.is_empty()) {
        message.insert("threadId".into(), json!(tid));
    }
    json!({ "message": Value::Object(message) })
}

fn operation_result(result: &Result<()>) -> (OperationState, &'static str) {
    match result {
        Ok(()) => (OperationState::Done, "Gmail acknowledged the change"),
        Err(GmailError::Rejected | GmailError::NotFound | GmailError::Unauthorized) => {
            (OperationState::Failed, "Gmail rejected the change")
        },
        Err(_) => (
            OperationState::Unknown,
            "Gmail response was interrupted; inspect the label before retrying",
        ),
    }
}
