//! Bidirectional Gmail REST v1 draft synchronization (`users.drafts.*`).
//!
//! - Remote Gmail drafts are imported into Moonmail's local composer drafts
//!   table even on read-only accounts (using GET endpoints only).
//! - Dirty local composer drafts are uploaded via `users.drafts.create` /
//!   `users.drafts.update`, and discarded synced drafts are removed via
//!   `users.drafts.delete`, strictly behind `&WriteAccess`.
use {
    crate::{
        Account, AddressPattern, Error, Result, WriteAccess,
        gmail_rest::{Client, GmailError, Lane},
        remote_drafts,
        store::SyncStore,
    },
    moonmail_core::MimeParser,
    moonmail_mime::StalwartParser,
    moonmail_store::{FileBlobs, display_text},
    std::collections::{HashMap, HashSet},
};

const MAX_DIRTY_DRAFTS_PER_PASS: usize = 100;

fn check_stop(stop: &impl Fn() -> bool) -> Result<()> {
    if stop() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

impl Client {
    /// Synchronize Gmail drafts with the local composer drafts table.
    /// Imports remote drafts for all accounts; uploads/deletes only when
    /// `&WriteAccess` is present.
    pub(crate) fn sync_drafts(
        &self,
        account: &str,
        store: &mut SyncStore<'_>,
        blobs: &FileBlobs,
        stop: &impl Fn() -> bool,
    ) -> Result<()> {
        check_stop(stop)?;
        self.import_remote_drafts(account, store, blobs, stop)?;
        if let Some(access) = &self.write {
            self.flush_draft_deletions(access, account, store, stop)?;
            self.upload_dirty_drafts(access, account, store, blobs, stop)?;
        }
        Ok(())
    }

    fn import_remote_drafts(
        &self,
        account: &str,
        store: &mut SyncStore<'_>,
        blobs: &FileBlobs,
        stop: &impl Fn() -> bool,
    ) -> Result<()> {
        let mut remote_entries: Vec<(String, String)> = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            check_stop(stop)?;
            let page = self.list_drafts(page_token.as_deref(), Lane::Background, stop)?;
            for draft in page.drafts {
                if !draft.id.is_empty() {
                    let msg_id = draft.message.map(|m| m.id).unwrap_or_default();
                    remote_entries.push((draft.id, msg_id));
                }
            }
            match page.next_page_token {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => break,
            }
        }

        let bindings: HashMap<String, (String, bool)> = store
            .reader()
            .gmail_rest_draft_bindings(account)?
            .into_iter()
            .map(|b| (b.remote_draft_id, (b.remote_message_id, b.dirty)))
            .collect();
        let pending_deletes: HashSet<String> = store
            .reader()
            .gmail_rest_draft_deletions(account)?
            .into_iter()
            .map(|(_, remote_id)| remote_id)
            .collect();

        let attachments = blobs.draft_attachments();
        let identities = store.reader().identities(account)?;
        let account_cfg = match &self.account {
            Some(cfg) => cfg.clone(),
            None => Account::gmail_rest(account)?,
        };
        let pattern = AddressPattern::compile(&account_cfg.address_pattern)
            .ok()
            .flatten();

        let mut first_error: Option<Error> = None;
        for (remote_draft_id, listed_msg_id) in &remote_entries {
            check_stop(stop)?;
            if pending_deletes.contains(remote_draft_id) {
                continue;
            }
            if let Some((bound_msg_id, dirty)) = bindings.get(remote_draft_id)
                && (*dirty || (!listed_msg_id.is_empty() && bound_msg_id == listed_msg_id))
            {
                continue;
            }
            let (resource, raw) = match self.get_draft(remote_draft_id, Lane::Background, stop) {
                Ok(found) => found,
                Err(GmailError::NotFound) => continue,
                Err(error) => return Err(error.into()),
            };
            let remote_msg_id = resource
                .message
                .as_ref()
                .map(|m| m.id.clone())
                .filter(|id| !id.is_empty())
                .unwrap_or_else(|| listed_msg_id.clone());
            let mut parsed = match StalwartParser::default().parse(&raw) {
                Ok(parsed) => parsed,
                Err(error) => {
                    first_error.get_or_insert(error.into());
                    continue;
                },
            };
            let body = display_text(&mut parsed);
            let draft = match remote_drafts::decode(
                &raw,
                &account_cfg,
                pattern.as_ref(),
                body,
                &attachments,
                &identities,
            ) {
                Ok(draft) => draft,
                Err(error) => {
                    first_error.get_or_insert(error);
                    continue;
                },
            };
            let remote_id_owned = remote_draft_id.clone();
            store.write_low("import_gmail_rest_draft", move |archive| {
                archive.import_gmail_rest_draft(&draft, &remote_id_owned, &remote_msg_id)
            })?;
        }

        let live_remote_ids: Vec<String> = remote_entries.into_iter().map(|(id, _)| id).collect();
        let account_owned = account.to_owned();
        store.write_low("retire_missing_gmail_rest_drafts", move |archive| {
            archive.retire_missing_gmail_rest_drafts(&account_owned, &live_remote_ids)
        })?;

        if let Some(error) = first_error {
            return Err(error);
        }
        Ok(())
    }

    fn upload_dirty_drafts(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        blobs: &FileBlobs,
        stop: &impl Fn() -> bool,
    ) -> Result<()> {
        let attachments = blobs.draft_attachments();
        let mut after = 0;
        let mut first_error: Option<Error> = None;
        for _ in 0..MAX_DIRTY_DRAFTS_PER_PASS {
            check_stop(stop)?;
            let account_owned = account.to_owned();
            let dirty = store.write_low("dirty_draft", move |archive| {
                archive.dirty_draft(&account_owned, after)
            })?;
            let Some((draft, revision)) = dirty else {
                break;
            };
            after = revision;
            let message_id = crate::message_id::message_id(draft.sender());
            let raw = match remote_drafts::encode(&draft, &message_id, &attachments) {
                Ok(raw) => raw,
                Err(error) => {
                    first_error.get_or_insert(error);
                    continue;
                },
            };
            let thread_id = store.reader().gmail_rest_thread_for_reply(
                account,
                (!draft.reply_id.is_empty()).then_some(draft.reply_id.as_str()),
                &draft.references,
            )?;
            let existing_remote = store
                .reader()
                .gmail_rest_draft_binding(account, &draft.id)?;
            let uploaded = match existing_remote.as_deref() {
                Some(remote_draft_id) => match self.update_draft(
                    access,
                    remote_draft_id,
                    &raw,
                    thread_id.as_deref(),
                    Lane::Now,
                ) {
                    Ok(resource) => resource,
                    Err(GmailError::NotFound) => {
                        self.create_draft(access, &raw, thread_id.as_deref(), Lane::Now)?
                    },
                    Err(error) => return Err(error.into()),
                },
                None => self.create_draft(access, &raw, thread_id.as_deref(), Lane::Now)?,
            };
            let remote_draft_id = uploaded.id;
            let remote_msg_id = uploaded.message.map(|m| m.id).unwrap_or_default();
            let account_owned = account.to_owned();
            let draft_id = draft.id.clone();
            store.write_low("record_gmail_rest_draft_sync", move |archive| {
                archive.record_gmail_rest_draft_sync(
                    &account_owned,
                    &draft_id,
                    revision,
                    &remote_draft_id,
                    &remote_msg_id,
                )
            })?;
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        Ok(())
    }

    fn flush_draft_deletions(
        &self,
        access: &WriteAccess,
        account: &str,
        store: &mut SyncStore<'_>,
        stop: &impl Fn() -> bool,
    ) -> Result<()> {
        loop {
            check_stop(stop)?;
            let deletions = store.reader().gmail_rest_draft_deletions(account)?;
            if deletions.is_empty() {
                return Ok(());
            }
            for (row_id, remote_draft_id) in deletions {
                check_stop(stop)?;
                match self.delete_draft(access, &remote_draft_id, Lane::Now) {
                    Ok(()) | Err(GmailError::NotFound) => {
                        store.write_low("finish_gmail_rest_draft_deletion", move |archive| {
                            archive.finish_gmail_rest_draft_deletion(row_id)
                        })?;
                    },
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
}
