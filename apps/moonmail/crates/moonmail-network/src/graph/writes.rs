use {
    super::{
        Client, GraphError, Result,
        folders::{escape_segment, unescape_segment},
    },
    crate::{Service, WriteAccess, store::SyncStore},
    moonmail_core::FolderChange,
    moonmail_store::{Draft, FileBlobs},
    serde::Deserialize,
    serde_json::{Value, json},
};

/// Draft payload for creating or updating a draft message via Microsoft Graph.
#[derive(Clone, Debug, Default)]
pub struct GraphDraft {
    pub subject: String,
    pub body: String,
    pub is_html: bool,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
}

impl GraphDraft {
    fn to_json(&self) -> Value {
        let recipients = |list: &[String]| -> Vec<Value> {
            list.iter()
                .map(|addr| json!({ "emailAddress": { "address": addr } }))
                .collect()
        };
        json!({
            "subject": self.subject,
            "body": {
                "contentType": if self.is_html { "HTML" } else { "Text" },
                "content": self.body,
            },
            "toRecipients": recipients(&self.to),
            "ccRecipients": recipients(&self.cc),
            "bccRecipients": recipients(&self.bcc),
        })
    }
}

#[derive(Deserialize)]
struct IdResponse {
    id: String,
}

#[derive(Deserialize)]
struct CategoriesResponse {
    #[serde(default)]
    categories: Vec<String>,
}

impl Client {
    pub fn set_read(&self, access: &WriteAccess, id: &str, read: bool) -> Result<()> {
        let url = self.endpoint(&["me", "messages", id])?;
        self.patch_json(access, url, &json!({ "isRead": read }), Service::Mail)?;
        Ok(())
    }

    pub fn set_flagged(&self, access: &WriteAccess, id: &str, flagged: bool) -> Result<()> {
        let url = self.endpoint(&["me", "messages", id])?;
        let status = if flagged { "flagged" } else { "notFlagged" };
        self.patch_json(
            access,
            url,
            &json!({ "flag": { "flagStatus": status } }),
            Service::Mail,
        )?;
        Ok(())
    }

    pub fn set_categories(
        &self,
        access: &WriteAccess,
        id: &str,
        categories: &[String],
    ) -> Result<()> {
        let url = self.endpoint(&["me", "messages", id])?;
        self.patch_json(
            access,
            url,
            &json!({ "categories": categories }),
            Service::Mail,
        )?;
        Ok(())
    }

    /// Move a message to `destination_folder_id`. With `Prefer: IdType="ImmutableId"`,
    /// Microsoft Graph preserves the returned message ID across moves.
    pub fn move_message(
        &self,
        access: &WriteAccess,
        id: &str,
        destination_folder_id: &str,
    ) -> Result<String> {
        let url = self.endpoint(&["me", "messages", id, "move"])?;
        let reply: IdResponse = self.post_json(
            access,
            url,
            &json!({ "destinationId": destination_folder_id }),
            Service::Mail,
        )?;
        Ok(reply.id)
    }

    pub fn copy_message(
        &self,
        access: &WriteAccess,
        id: &str,
        destination_folder_id: &str,
    ) -> Result<String> {
        let url = self.endpoint(&["me", "messages", id, "copy"])?;
        let reply: IdResponse = self.post_json(
            access,
            url,
            &json!({ "destinationId": destination_folder_id }),
            Service::Mail,
        )?;
        Ok(reply.id)
    }

    pub fn delete_message(&self, access: &WriteAccess, id: &str) -> Result<()> {
        let url = self.endpoint(&["me", "messages", id])?;
        self.delete(access, url, Service::Mail)
    }

    pub fn create_draft(&self, access: &WriteAccess, draft: &GraphDraft) -> Result<String> {
        let url = self.endpoint(&["me", "messages"])?;
        let reply: IdResponse = self.post_json(access, url, &draft.to_json(), Service::Mail)?;
        Ok(reply.id)
    }

    pub fn update_draft(&self, access: &WriteAccess, id: &str, draft: &GraphDraft) -> Result<()> {
        let url = self.endpoint(&["me", "messages", id])?;
        self.patch_json(access, url, &draft.to_json(), Service::Mail)?;
        Ok(())
    }

    pub fn create_folder(
        &self,
        access: &WriteAccess,
        parent_id: Option<&str>,
        display_name: &str,
    ) -> Result<String> {
        let url = match parent_id {
            Some(parent) => self.endpoint(&["me", "mailFolders", parent, "childFolders"])?,
            None => self.endpoint(&["me", "mailFolders"])?,
        };
        let reply: IdResponse = self.post_json(
            access,
            url,
            &json!({ "displayName": display_name }),
            Service::Mail,
        )?;
        Ok(reply.id)
    }

    pub fn rename_folder(
        &self,
        access: &WriteAccess,
        folder_id: &str,
        display_name: &str,
    ) -> Result<()> {
        let url = self.endpoint(&["me", "mailFolders", folder_id])?;
        self.patch_json(
            access,
            url,
            &json!({ "displayName": display_name }),
            Service::Mail,
        )?;
        Ok(())
    }

    pub fn delete_folder(&self, access: &WriteAccess, folder_id: &str) -> Result<()> {
        let url = self.endpoint(&["me", "mailFolders", folder_id])?;
        self.delete(access, url, Service::Mail)
    }
}

impl Client {
    pub(crate) fn flush_edits(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        stop: &impl Fn() -> bool,
    ) -> crate::Result<()> {
        let boundary = || {
            if stop() {
                Err(crate::Error::Cancelled)
            } else {
                Ok(())
            }
        };
        self.flush_flags(access, account, store, &boundary)?;
        self.flush_keywords(access, account, store, &boundary)?;
        self.flush_moves(access, account, store, &boundary)?;
        self.flush_folder_edits(access, account, store, &boundary)?;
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
            let flags = store.reader().graph_flags(account, after, 64)?;
            let Some(last) = flags.last() else {
                return Ok(());
            };
            after = last.id;
            let mut accepted = Vec::new();
            let mut failure = None;
            for flag in flags {
                boundary()?;
                let outcome = match flag.kind.as_str() {
                    "seen" => self.set_read(access, &flag.remote, flag.value),
                    "flagged" => self.set_flagged(access, &flag.remote, flag.value),
                    _ => Ok(()),
                };
                match outcome {
                    Ok(()) | Err(GraphError::NotFound) => accepted.push(flag),
                    Err(error) => {
                        failure = Some(error);
                        break;
                    },
                }
            }
            if !accepted.is_empty() {
                store.write_low("acknowledge_graph_flags", move |archive| {
                    let refs: Vec<&_> = accepted.iter().collect();
                    archive.acknowledge_graph_flags(&refs)
                })?;
            }
            if let Some(error) = failure {
                return Err(error.into());
            }
        }
    }

    fn flush_keywords(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        boundary: &impl Fn() -> crate::Result<()>,
    ) -> crate::Result<()> {
        let mut after = 0;
        loop {
            let ops = store.reader().keyword_operations(account, after)?;
            if ops.is_empty() {
                return Ok(());
            }
            for op in ops {
                after = op.id;
                if op.state != "queued" || op.epoch != 0 {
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
                let remote = store.reader().graph_remote(account, op.uid)?;
                let mut url = self.endpoint(&["me", "messages", &remote])?;
                url.query_pairs_mut().append_pair("$select", "categories");
                let current = match self.get_json::<CategoriesResponse>(url, Service::Mail) {
                    Ok(resp) => resp.categories,
                    Err(GraphError::NotFound) => {
                        store.write_low("block_keyword", move |archive| {
                            archive.block_keyword(op_id, "Message no longer exists on server")
                        })?;
                        continue;
                    },
                    Err(error) => return Err(error.into()),
                };
                let mut updated = current;
                if op.value {
                    if !updated.iter().any(|c| c.eq_ignore_ascii_case(&op.keyword)) {
                        updated.push(op.keyword.clone());
                    }
                } else {
                    updated.retain(|c| !c.eq_ignore_ascii_case(&op.keyword));
                }
                match self.set_categories(access, &remote, &updated) {
                    Ok(()) => {
                        store.write_low("acknowledge_keyword", move |archive| {
                            archive.acknowledge_keyword(op_id)
                        })?;
                    },
                    Err(GraphError::Rejected(_)) => {
                        store.write_low("reject_keyword", move |archive| {
                            archive.reject_keyword(
                                op_id,
                                "Microsoft Graph rejected the category change",
                            )
                        })?;
                    },
                    Err(GraphError::NotFound) => {
                        store.write_low("block_keyword", move |archive| {
                            archive.block_keyword(op_id, "Message no longer exists on server")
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
        let folders = store.reader().graph_folder_map(account)?;
        for op in store.reader().pending_moves(account)? {
            boundary()?;
            if op.epoch != 0 {
                continue;
            }
            let op_id = op.id;
            let find = |id| {
                folders
                    .iter()
                    .find(|f| f.mailbox == id)
                    .map(|f| f.remote.as_str())
            };
            let (Some(source), Some(dest)) = (find(op.source_id), find(op.destination_id)) else {
                store.write_low("fail_queued_move", move |archive| {
                    archive.fail_queued_move(op_id, "Mailbox disappeared")
                })?;
                continue;
            };
            let remote = store.reader().graph_remote(account, op.uid)?;
            if store.write_low("claim_move", move |archive| archive.claim_move(op_id))? {
                let outcome = if op.kind == "copy" {
                    self.copy_message(access, &remote, dest).map(|_| ())
                } else if source == dest {
                    Ok(())
                } else {
                    self.move_message(access, &remote, dest).map(|_| ())
                };
                let (state, detail) = operation_result(&outcome);
                store.write_low("finish_move", move |archive| {
                    archive.finish_move(op_id, state, detail)
                })?;
                outcome?;
            }
        }
        Ok(())
    }

    fn flush_folder_edits(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        boundary: &impl Fn() -> crate::Result<()>,
    ) -> crate::Result<()> {
        let Some(op) = store.reader().pending_folder_edit(account)? else {
            return Ok(());
        };
        boundary()?;
        let folders = store.reader().graph_folder_map(account)?;
        let by_path = |path: &str| {
            folders
                .iter()
                .find(|f| f.path == path)
                .map(|f| f.remote.as_str())
        };
        let op_id = op.id;
        if op.members.iter().any(|m| {
            m.epoch != 0
                || !folders
                    .iter()
                    .any(|f| f.mailbox == m.id && f.path == m.name)
        }) {
            store.write_low("fail_folder_edit", move |archive| {
                archive.fail_folder_edit(op_id, "Folder changed since queuing")
            })?;
            return Ok(());
        }
        if store.write_low("claim_folder_edit", move |archive| {
            archive.claim_folder_edit(op_id)
        })? {
            let outcome: Result<()> = match &op.change {
                FolderChange::Create { name } => {
                    let (parent, leaf) = match name.rsplit_once('/') {
                        Some((prefix, leaf)) => (
                            Some(by_path(prefix).ok_or_else(|| {
                                GraphError::Rejected("parent folder missing".into())
                            })?),
                            unescape_segment(leaf),
                        ),
                        None => (None, unescape_segment(name)),
                    };
                    self.create_folder(access, parent, &leaf).map(|_| ())
                },
                FolderChange::Rename {
                    source,
                    destination,
                } => {
                    let id = by_path(source)
                        .ok_or_else(|| GraphError::Rejected("source folder missing".into()))?;
                    let leaf = destination
                        .rsplit_once('/')
                        .map_or(destination.as_str(), |(_, leaf)| leaf);
                    let display = unescape_segment(leaf);
                    let _ = escape_segment(&display);
                    self.rename_folder(access, id, &display)
                },
                FolderChange::Delete { name } => {
                    let id = by_path(name)
                        .ok_or_else(|| GraphError::Rejected("folder missing".into()))?;
                    self.delete_folder(access, id)
                },
            };
            let (state, detail) = operation_result(&outcome);
            store.write_low("finish_folder_edit", move |archive| {
                archive.finish_folder_edit(&op, state, detail)
            })?;
            outcome?;
            self.refresh_folders(store, account)?;
        }
        Ok(())
    }

    pub(crate) fn flush_deletions(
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
            let page = store.reader().graph_deletions(account, 64)?;
            if page.is_empty() {
                return Ok(());
            }
            let claims = {
                let page_owned = page.clone();
                store.write_low("claim_graph_deletions", move |archive| {
                    archive.claim_graph_deletions(&page_owned)
                })?
            };
            for (op, won) in page.into_iter().zip(claims) {
                if !won {
                    continue;
                }
                if stop() {
                    return Err(crate::Error::Cancelled);
                }
                let op_id = op.id;
                match self.delete_message(access, &op.email) {
                    Ok(()) | Err(GraphError::NotFound) => {
                        store.write_low("finish_expunge", move |archive| {
                            archive.finish_expunge(op_id, "done")
                        })?;
                    },
                    Err(GraphError::Rejected(_)) => {
                        store.write_low("finish_expunge", move |archive| {
                            archive.finish_expunge(op_id, "unsupported")
                        })?;
                    },
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }

    pub(crate) fn flush_drafts(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        _blobs: &FileBlobs,
        stop: &impl Fn() -> bool,
    ) -> crate::Result<()> {
        let drafts_folder = match store
            .reader()
            .role_mailbox(account, moonmail_core::MailboxRole::Drafts)
        {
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
            let payload = draft_to_graph(&draft);
            let message_id = crate::message_id::message_id(draft.sender());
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
            let remote_id = match existing_remote {
                Some(remote) => match self.update_draft(access, &remote, &payload) {
                    Ok(()) => remote,
                    Err(GraphError::NotFound) => self.create_draft(access, &payload)?,
                    Err(error) => return Err(error.into()),
                },
                None => self.create_draft(access, &payload)?,
            };
            let uid = {
                let account_owned = account.to_owned();
                let remote_owned = remote_id.clone();
                store.write_low("graph_uid", move |archive| {
                    archive.graph_uid(&account_owned, &remote_owned)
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
}

fn draft_to_graph(draft: &Draft) -> GraphDraft {
    let split = |field: &str| -> Vec<String> {
        crate::parse_recipients(field)
            .map(|list| list.into_iter().map(|a| a.address).collect())
            .unwrap_or_default()
    };
    GraphDraft {
        subject: draft.subject.clone(),
        body: draft.body.clone(),
        is_html: false,
        to: split(&draft.recipients),
        cc: split(&draft.cc),
        bcc: split(&draft.bcc),
    }
}

fn operation_result(result: &Result<()>) -> (&'static str, &'static str) {
    match result {
        Ok(()) => ("done", "Microsoft Graph acknowledged the change"),
        Err(
            GraphError::Rejected(_)
            | GraphError::NotFound
            | GraphError::Unauthorized
            | GraphError::Blocked(_),
        ) => ("failed", "Microsoft Graph rejected the change"),
        Err(_) => (
            "unknown",
            "Microsoft Graph response was interrupted; inspect the folder before retrying",
        ),
    }
}
