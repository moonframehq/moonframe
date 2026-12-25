use {
    super::{Client, GraphError, Result},
    crate::{Account, AddressPattern, Service, WriteAccess, store::SyncStore},
    base64::Engine,
    moonmail_core::{BlobStore, MailboxRole},
    moonmail_store::{DeletionState, Draft, FileBlobs},
    serde::Deserialize,
    serde_json::{Value, json},
};

/// Maximum single attachment size supported by Graph `POST /me/messages/{id}/attachments`.
pub(super) const MAX_GRAPH_ATTACHMENT_BYTES: usize = 3 * 1024 * 1024;

/// File attachment uploaded alongside a Graph draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphAttachment {
    pub name: String,
    pub content_bytes: Vec<u8>,
}

/// Draft payload for creating or updating a draft message via Microsoft Graph.
#[derive(Clone, Debug, Default)]
pub struct GraphDraft {
    pub subject: String,
    pub body: String,
    pub is_html: bool,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub internet_message_id: Option<String>,
    pub attachments: Vec<GraphAttachment>,
}

impl GraphDraft {
    fn base_json(&self) -> serde_json::Map<String, Value> {
        let recipients = |list: &[String]| -> Vec<Value> {
            list.iter()
                .map(|addr| json!({ "emailAddress": { "address": addr } }))
                .collect()
        };
        let mut map = serde_json::Map::new();
        map.insert("subject".into(), json!(self.subject));
        map.insert(
            "body".into(),
            json!({
                "contentType": if self.is_html { "HTML" } else { "Text" },
                "content": self.body,
            }),
        );
        map.insert("toRecipients".into(), json!(recipients(&self.to)));
        map.insert("ccRecipients".into(), json!(recipients(&self.cc)));
        map.insert("bccRecipients".into(), json!(recipients(&self.bcc)));
        map
    }

    fn to_create_json(&self) -> Value {
        let mut map = self.base_json();
        if let Some(id) = &self.internet_message_id
            && !id.is_empty()
        {
            let formatted = if id.starts_with('<') && id.ends_with('>') {
                id.clone()
            } else {
                format!("<{id}>")
            };
            map.insert("internetMessageId".into(), json!(formatted));
        }
        Value::Object(map)
    }

    fn to_update_json(&self) -> Value {
        Value::Object(self.base_json())
    }
}

#[derive(Deserialize)]
struct IdResponse {
    id: String,
}

#[derive(Deserialize)]
struct AttachmentList {
    #[serde(default)]
    value: Vec<IdResponse>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MessageMeta {
    #[serde(default)]
    pub(super) parent_folder_id: Option<String>,
    #[serde(default)]
    pub(super) is_draft: Option<bool>,
    #[serde(default)]
    pub(super) change_key: Option<String>,
}

fn is_definite_draft_rejection(error: &GraphError) -> bool {
    matches!(
        error,
        GraphError::Rejected(_)
            | GraphError::Unauthorized
            | GraphError::Blocked(_)
            | GraphError::ReadOnly
            | GraphError::Throttled { .. }
            | GraphError::NotFound
    )
}

fn parse_optional_recipients(field: &str) -> Option<Vec<String>> {
    if field.trim().is_empty() {
        return Some(Vec::new());
    }
    crate::parse_recipients(field)
        .ok()
        .map(|list| list.into_iter().map(|a| a.address).collect())
}

fn draft_to_graph(
    draft: &Draft,
    attachments_blobs: &FileBlobs,
    message_id: &str,
) -> Option<GraphDraft> {
    let to = parse_optional_recipients(&draft.recipients)?;
    let cc = parse_optional_recipients(&draft.cc)?;
    let bcc = parse_optional_recipients(&draft.bcc)?;
    let mut attachments = Vec::with_capacity(draft.attachments.len());
    for item in &draft.attachments {
        if item.bytes as usize > MAX_GRAPH_ATTACHMENT_BYTES {
            return None;
        }
        let bytes = attachments_blobs.get(&item.blob).ok()?;
        if bytes.len() > MAX_GRAPH_ATTACHMENT_BYTES {
            return None;
        }
        attachments.push(GraphAttachment {
            name: item.name.clone(),
            content_bytes: bytes,
        });
    }
    Some(GraphDraft {
        subject: draft.subject.clone(),
        body: draft.body.clone(),
        is_html: false,
        to,
        cc,
        bcc,
        internet_message_id: Some(message_id.to_owned()),
        attachments,
    })
}

impl Client {
    pub(super) fn get_message_meta(&self, id: &str) -> Result<MessageMeta> {
        let mut url = self.endpoint(&["me", "messages", id])?;
        url.query_pairs_mut()
            .append_pair("$select", "id,parentFolderId,isDraft,changeKey");
        self.get_json(url, Service::Mail)
    }

    pub fn create_draft(&self, access: &WriteAccess, draft: &GraphDraft) -> Result<String> {
        let url = self.endpoint(&["me", "messages"])?;
        let reply: IdResponse =
            self.post_json(access, url, &draft.to_create_json(), Service::Mail)?;
        if let Err(error) = self.upload_attachments(access, &reply.id, &draft.attachments) {
            // Avoid leaving a file-less draft behind on the server.
            let _ = self.delete_message(access, &reply.id);
            return Err(error);
        }
        Ok(reply.id)
    }

    pub fn update_draft(&self, access: &WriteAccess, id: &str, draft: &GraphDraft) -> Result<()> {
        let url = self.endpoint(&["me", "messages", id])?;
        self.patch_json(access, url, &draft.to_update_json(), Service::Mail)?;
        self.replace_attachments(access, id, &draft.attachments)?;
        Ok(())
    }

    pub fn list_attachments(&self, message_id: &str) -> Result<Vec<String>> {
        let mut url = self.endpoint(&["me", "messages", message_id, "attachments"])?;
        url.query_pairs_mut().append_pair("$select", "id");
        let list: AttachmentList = self.get_json(url, Service::Mail)?;
        Ok(list.value.into_iter().map(|a| a.id).collect())
    }

    pub fn add_file_attachment(
        &self,
        access: &WriteAccess,
        message_id: &str,
        name: &str,
        bytes: &[u8],
    ) -> Result<String> {
        if bytes.len() > MAX_GRAPH_ATTACHMENT_BYTES {
            return Err(GraphError::Rejected(
                "attachment exceeds Microsoft Graph 3 MiB single-request limit".into(),
            ));
        }
        let url = self.endpoint(&["me", "messages", message_id, "attachments"])?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        let reply: IdResponse = self.post_json(
            access,
            url,
            &json!({
                "@odata.type": "#microsoft.graph.fileAttachment",
                "name": name,
                "contentType": "application/octet-stream",
                "contentBytes": encoded,
            }),
            Service::Mail,
        )?;
        Ok(reply.id)
    }

    pub fn delete_attachment(
        &self,
        access: &WriteAccess,
        message_id: &str,
        attachment_id: &str,
    ) -> Result<()> {
        let url = self.endpoint(&["me", "messages", message_id, "attachments", attachment_id])?;
        self.delete(access, url, Service::Mail)
    }

    fn upload_attachments(
        &self,
        access: &WriteAccess,
        message_id: &str,
        attachments: &[GraphAttachment],
    ) -> Result<()> {
        for att in attachments {
            self.add_file_attachment(access, message_id, &att.name, &att.content_bytes)?;
        }
        Ok(())
    }

    fn replace_attachments(
        &self,
        access: &WriteAccess,
        message_id: &str,
        attachments: &[GraphAttachment],
    ) -> Result<()> {
        let existing = self.list_attachments(message_id)?;
        for att_id in existing {
            match self.delete_attachment(access, message_id, &att_id) {
                Ok(()) | Err(GraphError::NotFound) => {},
                Err(error) => return Err(error),
            }
        }
        self.upload_attachments(access, message_id, attachments)
    }

    pub(crate) fn flush_draft_cleanups(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        stop: &impl Fn() -> bool,
    ) -> crate::Result<()> {
        loop {
            if stop() {
                return Err(crate::Error::Cancelled);
            }
            let page = store.reader().graph_draft_cleanups(account, 64)?;
            if page.is_empty() {
                return Ok(());
            }
            for op in page {
                if stop() {
                    return Err(crate::Error::Cancelled);
                }
                let op_id = op.id;
                // Re-check remote state before claiming so transient read/auth
                // failures never strand the cleanup request.
                let still_draft = match self.get_message_meta(&op.remote) {
                    Ok(meta) => meta.is_draft != Some(false),
                    Err(GraphError::NotFound) => false,
                    Err(error) => return Err(error.into()),
                };
                if !still_draft {
                    store.write_low("finish_graph_draft_cleanup", move |archive| {
                        archive.finish_graph_draft_cleanup(op_id, DeletionState::Done)
                    })?;
                    continue;
                }
                let claimed = store.write_low("claim_graph_draft_cleanup", move |archive| {
                    archive.claim_graph_draft_cleanup(op_id)
                })?;
                if !claimed {
                    continue;
                }
                match self.delete_message(access, &op.remote) {
                    Ok(()) | Err(GraphError::NotFound) => {
                        store.write_low("finish_graph_draft_cleanup", move |archive| {
                            archive.finish_graph_draft_cleanup(op_id, DeletionState::Done)
                        })?;
                    },
                    Err(GraphError::Rejected(_)) => {
                        store.write_low("finish_graph_draft_cleanup", move |archive| {
                            archive.finish_graph_draft_cleanup(op_id, DeletionState::Unsupported)
                        })?;
                    },
                    Err(error) => {
                        if is_definite_draft_rejection(&error) {
                            store.write_low("requeue_graph_draft_cleanup", move |archive| {
                                archive.requeue_graph_draft_cleanup(op_id)
                            })?;
                        }
                        return Err(error.into());
                    },
                }
            }
        }
    }

    pub(crate) fn flush_drafts(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        blobs: &FileBlobs,
        stop: &impl Fn() -> bool,
    ) -> crate::Result<()> {
        self.flush_draft_cleanups(access, account, store, stop)?;
        let drafts_folder = match store.reader().role_mailbox(account, MailboxRole::Drafts) {
            Ok(id) => store
                .reader()
                .graph_folder_map(account)?
                .into_iter()
                .find(|f| f.mailbox == id)
                .map(|f| f.path),
            Err(moonmail_store::Error::Invalid(_)) => None,
            Err(error) => return Err(error.into()),
        };
        let Some(folder_path) = drafts_folder else {
            return Ok(());
        };
        let attachments_blobs = blobs.draft_attachments();
        let mut after = 0;
        for _ in 0..50 {
            if stop() {
                return Err(crate::Error::Cancelled);
            }
            let account_owned = account.to_owned();
            let dirty = store.write_low("dirty_draft", move |archive| {
                archive.dirty_draft(&account_owned, after)
            })?;
            let Some((draft, revision)) = dirty else {
                break;
            };
            after = revision;
            let message_id = crate::message_id::message_id(draft.sender());
            // Drafts with oversized attachments (> 3 MiB) or incomplete
            // recipient addresses stay local rather than syncing lossily.
            let Some(payload) = draft_to_graph(&draft, &attachments_blobs, &message_id) else {
                continue;
            };
            let claimed = {
                let draft = draft.clone();
                let folder = folder_path.clone();
                let message_id = message_id.clone();
                store.write_low("claim_draft_upload", move |archive| {
                    archive.claim_draft_upload(&draft, revision, &folder, &message_id)
                })?
            };
            if !claimed {
                continue;
            }
            let existing_remote = store.reader().graph_draft_remote(account, &draft.id)?;
            let outcome = match existing_remote {
                Some(remote) => match self.update_draft(access, &remote, &payload) {
                    Ok(()) => Ok(remote),
                    Err(GraphError::NotFound) => self.create_draft(access, &payload),
                    Err(error) => {
                        // PATCH on a known ImmutableId is idempotent: release
                        // the claim so later edits or syncs can retry.
                        let id = message_id.clone();
                        store.write_low("retry_draft_upload", move |archive| {
                            archive.retry_draft_upload(&id)
                        })?;
                        return Err(error.into());
                    },
                },
                None => self.create_draft(access, &payload),
            };
            let remote_id = match outcome {
                Ok(id) => id,
                Err(error) => {
                    if is_definite_draft_rejection(&error) {
                        let id = message_id.clone();
                        store.write_low("retry_draft_upload", move |archive| {
                            archive.retry_draft_upload(&id)
                        })?;
                    }
                    return Err(error.into());
                },
            };
            let change_key = self
                .get_message_meta(&remote_id)
                .ok()
                .and_then(|meta| meta.change_key);
            let uid = {
                let account_owned = account.to_owned();
                let remote_owned = remote_id.clone();
                store.write_low("graph_uid", move |archive| {
                    let uid = archive.graph_uid(&account_owned, &remote_owned)?;
                    archive.record_graph_draft_change_key(
                        &account_owned,
                        &remote_owned,
                        change_key.as_deref(),
                        false,
                    )?;
                    Ok(uid)
                })?
            };
            let account_owned = account.to_owned();
            let folder = folder_path.clone();
            store.write_low("accept_graph_draft_upload", move |archive| {
                archive.accept_graph_draft_upload(&account_owned, &folder, uid, &message_id)
            })?;
        }
        Ok(())
    }

    /// Import remote Outlook drafts from the synced Drafts folder into the
    /// editable `drafts` table, reconcile any uncertain `draft_uploads` claims,
    /// and retire clean local drafts removed on the server.
    pub(crate) fn import_remote_drafts(
        &self,
        account_email: &str,
        store: &mut SyncStore<'_>,
        blobs: &FileBlobs,
        stop: &impl Fn() -> bool,
    ) -> crate::Result<()> {
        let drafts_folder = match store
            .reader()
            .role_mailbox(account_email, MailboxRole::Drafts)
        {
            Ok(id) => store
                .reader()
                .graph_folder_map(account_email)?
                .into_iter()
                .find(|f| f.mailbox == id),
            Err(moonmail_store::Error::Invalid(_)) => None,
            Err(error) => return Err(error.into()),
        };
        let Some(folder) = drafts_folder else {
            return Ok(());
        };
        // Only retire/reconcile once the Drafts folder delta pass has completed.
        if folder.next_link.is_some() {
            return Ok(());
        }
        {
            let account = account_email.to_owned();
            let path = folder.path.clone();
            let mailbox = folder.mailbox;
            store.write_low("retire_missing_graph_drafts", move |archive| {
                archive.retire_missing_graph_drafts(&account, &path, mailbox)
            })?;
        }
        let account = Account::microsoft_graph(account_email)?;
        let attachments = blobs.draft_attachments();
        let identities = store.reader().identities(account_email)?;
        let pattern = AddressPattern::compile(&account.address_pattern)
            .ok()
            .flatten();
        let mut after = 0;
        loop {
            if stop() {
                return Err(crate::Error::Cancelled);
            }
            let Some(source) = store.reader().unimported_graph_draft(
                account_email,
                &folder.path,
                folder.mailbox,
                after,
            )?
            else {
                break;
            };
            let uid = source.uid;
            after = uid;
            if let Some(upload_id) = source.upload {
                let account_owned = account_email.to_owned();
                let path = folder.path.clone();
                if store.write_low("reconcile_graph_draft_upload", move |archive| {
                    archive.reconcile_graph_draft_upload(&account_owned, &path, uid, &upload_id)
                })? {
                    continue;
                }
            }
            let Ok(raw) = blobs.get(&source.blob) else {
                continue;
            };
            let Ok(draft) = crate::remote_drafts::decode(
                &raw,
                &account,
                pattern.as_ref(),
                source.body,
                &attachments,
                &identities,
            ) else {
                continue;
            };
            let path = folder.path.clone();
            store.write_low("import_remote_draft", move |archive| {
                archive.import_remote_draft(&draft, &path, 0, uid)
            })?;
        }
        // Refresh clean imported drafts whose remote content changed in Outlook,
        // while preserving any dirty local edits.
        let mut refresh_after = 0;
        loop {
            if stop() {
                return Err(crate::Error::Cancelled);
            }
            let Some(source) = store.reader().refreshable_graph_draft(
                account_email,
                &folder.path,
                folder.mailbox,
                refresh_after,
            )?
            else {
                break;
            };
            let uid = source.uid;
            refresh_after = uid;
            let Ok(raw) = blobs.get(&source.blob) else {
                continue;
            };
            let Ok(draft) = crate::remote_drafts::decode(
                &raw,
                &account,
                pattern.as_ref(),
                source.body,
                &attachments,
                &identities,
            ) else {
                continue;
            };
            let account_owned = account_email.to_owned();
            let path = folder.path.clone();
            store.write_low("apply_graph_draft_refresh", move |archive| {
                archive.apply_graph_draft_refresh(&account_owned, &path, uid, &draft)
            })?;
        }
        let account_owned = account_email.to_owned();
        let path = folder.path.clone();
        let mailbox = folder.mailbox;
        store.write_low("reconcile_missing_graph_draft_uploads", move |archive| {
            archive.reconcile_missing_graph_draft_uploads(&account_owned, &path, mailbox)
        })?;
        Ok(())
    }
}
