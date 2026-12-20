//! Gmail REST v1 incoming sync:
//! - `users.labels.list` -> `MailboxRole` SPECIAL-USE mapping
//! - Windowed headers-first sync (`users.messages.list` + `format=metadata`)
//! - On-demand raw RFC 5322 fetch (`format=raw`, exact bytes stored in `BlobStore`)
//! - Incremental delta sync (`users.history.list` with `historyId` checkpointing,
//!   cleanly falling back to a full windowed resync on HTTP 404/410 history expiry)
use {
    crate::{
        Error, Result,
        gmail_rest::{
            Client, GmailError, Lane,
            labels::{LABEL_INBOX, is_non_mailbox_label, to_store_labels},
            types::to_store_metadata,
        },
        store::SyncStore,
    },
    moonmail_core::MessageId,
    moonmail_mime::StalwartParser,
    moonmail_store::{Archive, ArchiveWriterHandle, FileBlobs, StoredMime},
    std::{
        collections::{BTreeSet, HashMap, HashSet},
        path::Path,
    },
};

/// Default windowed sync horizon in days (configurable per account or `SyncConfig`).
pub const DEFAULT_SYNC_WINDOW_DAYS: u32 = 14;
const METADATA_BATCH_COMMIT: usize = 32;

/// Configuration controlling windowed sync horizon and body hydration behavior.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SyncConfig {
    /// Days of mail to fetch in a windowed initial/full sync.
    /// `0` disables the date filter (syncs all mail).
    pub window_days: u32,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            window_days: DEFAULT_SYNC_WINDOW_DAYS,
        }
    }
}

fn check_stop(stop: &impl Fn() -> bool) -> Result<()> {
    if stop() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

impl Client {
    /// Refresh Gmail labels and persist SPECIAL-USE roles into `Archive`.
    pub(crate) fn refresh_labels(
        &self,
        account: &str,
        store: &mut SyncStore<'_>,
        lane: Lane,
        stop: &impl Fn() -> bool,
    ) -> Result<()> {
        check_stop(stop)?;
        let labels = self.list_labels(lane, stop)?;
        let rows = to_store_labels(&labels);
        let account = account.to_owned();
        store.write_low("gmail_rest_labels", move |archive| {
            archive.gmail_rest_labels(&account, &rows)
        })?;
        Ok(())
    }

    /// Synchronize one Gmail REST account against a direct `Archive`.
    pub fn sync(
        &self,
        account: &str,
        archive: &mut Archive,
        blobs: &FileBlobs,
        progress: impl FnMut(String),
        stop: impl Fn() -> bool,
    ) -> Result<()> {
        let mut store = SyncStore::direct(archive);
        let config = SyncConfig {
            window_days: self.sync_window_days.unwrap_or(DEFAULT_SYNC_WINDOW_DAYS),
        };
        self.sync_store_with_config(account, &mut store, blobs, config, progress, stop)
    }

    /// Synchronize with an explicit [`SyncConfig`] (useful for configurable window tests).
    pub fn sync_with_config(
        &self,
        account: &str,
        archive: &mut Archive,
        blobs: &FileBlobs,
        config: SyncConfig,
        progress: impl FnMut(String),
        stop: impl Fn() -> bool,
    ) -> Result<()> {
        let mut store = SyncStore::direct(archive);
        self.sync_store_with_config(account, &mut store, blobs, config, progress, stop)
    }

    /// Fetch the raw RFC 5322 message (`format=raw`) on demand, store exact
    /// original bytes in `BlobStore`, and hydrate `Archive` without duplicating
    /// message rows or occurrences.
    pub fn fetch_raw_message(
        &self,
        account: &str,
        remote_id: &str,
        lane: Lane,
        archive: &mut Archive,
        blobs: &FileBlobs,
        stop: &impl Fn() -> bool,
    ) -> Result<(MessageId, Vec<u8>)> {
        let mut store = SyncStore::direct(archive);
        self.fetch_raw_message_store(account, remote_id, lane, &mut store, blobs, stop)
    }

    pub(crate) fn fetch_raw_message_store(
        &self,
        account: &str,
        remote_id: &str,
        lane: Lane,
        store: &mut SyncStore<'_>,
        blobs: &FileBlobs,
        stop: &impl Fn() -> bool,
    ) -> Result<(MessageId, Vec<u8>)> {
        check_stop(stop)?;
        let (_resource, raw) = self.get_message_raw(remote_id, lane, stop)?;
        check_stop(stop)?;
        let stored = StoredMime::prepare(&StalwartParser::default(), blobs, &raw)?;
        let account = account.to_owned();
        let remote = remote_id.to_owned();
        let id = match lane {
            Lane::Now => store.write_high("hydrate_gmail_rest_raw", move |archive| {
                archive.hydrate_gmail_rest_raw(&account, &remote, stored)
            })?,
            Lane::Background => store.write_low("hydrate_gmail_rest_raw", move |archive| {
                archive.hydrate_gmail_rest_raw(&account, &remote, stored)
            })?,
        };
        Ok((id, raw))
    }

    /// Fetch a message's raw RFC 5322 body on demand, routing SQLite hydration
    /// through an optional `ArchiveWriterHandle` (used by `moonmail-app` when
    /// opening a headers-only message without blocking the UI thread).
    pub fn fetch_raw_message_with_writer(
        &self,
        root: &Path,
        account: &str,
        remote_id: &str,
        lane: Lane,
        writer: Option<ArchiveWriterHandle>,
        stop: &impl Fn() -> bool,
    ) -> Result<(MessageId, Vec<u8>)> {
        let mut store = SyncStore::open(root, writer)?;
        self.fetch_raw_message_store(
            account,
            remote_id,
            lane,
            &mut store,
            &FileBlobs::new(root),
            stop,
        )
    }

    /// Fetch a message's raw RFC 5322 body on demand given its local [`MessageId`].
    pub fn fetch_raw_by_id(
        &self,
        account: &str,
        id: MessageId,
        lane: Lane,
        archive: &mut Archive,
        blobs: &FileBlobs,
        stop: &impl Fn() -> bool,
    ) -> Result<Option<Vec<u8>>> {
        let Some((remote_id, _fetched)) = archive.gmail_rest_remote_for_message(account, id)?
        else {
            return Ok(None);
        };
        let (_, raw) = self.fetch_raw_message(account, &remote_id, lane, archive, blobs, stop)?;
        Ok(Some(raw))
    }

    pub(crate) fn sync_store(
        &self,
        account: &str,
        store: &mut SyncStore<'_>,
        blobs: &FileBlobs,
        progress: impl FnMut(String),
        stop: impl Fn() -> bool,
    ) -> Result<()> {
        let config = SyncConfig {
            window_days: self.sync_window_days.unwrap_or(DEFAULT_SYNC_WINDOW_DAYS),
        };
        self.sync_store_with_config(account, store, blobs, config, progress, stop)
    }

    pub(crate) fn sync_store_with_config(
        &self,
        account: &str,
        store: &mut SyncStore<'_>,
        blobs: &FileBlobs,
        config: SyncConfig,
        mut progress: impl FnMut(String),
        stop: impl Fn() -> bool,
    ) -> Result<()> {
        check_stop(&stop)?;
        self.refresh_labels(account, store, Lane::Background, &stop)?;

        // Flush durable local mutations only when `&WriteAccess` is present.
        // Read-only accounts keep edits queued and log a dry-run entry.
        match &self.write {
            None => {
                crate::dry_run::record(store, account)?;
            },
            Some(access) => {
                if store.reader().mail_edits_pending(account)? {
                    self.flush_edits(access, account, store, &stop)?;
                }
            },
        }

        let (history_id, saved_window_since) = store.reader().gmail_rest_state(account)?;
        let requested_since = window_since_timestamp(config.window_days);
        let mut runner = SyncRunner {
            client: self,
            account,
            store,
            config,
            stop: &stop,
        };
        if let Some(cursor) = history_id {
            if let Some(old_since) = saved_window_since {
                let widened = match requested_since {
                    None => true,
                    Some(new_since) => new_since < old_since.saturating_sub(3_600),
                };
                if widened {
                    progress("Backfilling older Gmail headers".into());
                    runner.backfill_older(old_since, requested_since)?;
                }
            }
            progress("Checking Gmail changes".into());
            match runner.delta(&cursor) {
                Ok(()) => {},
                Err(Error::GmailRest(GmailError::HistoryExpired)) => {
                    tracing::info!(
                        "Gmail history cursor expired (404/410); running full windowed resync"
                    );
                    let account_owned = account.to_owned();
                    runner
                        .store
                        .write_low("invalidate_gmail_rest", move |archive| {
                            archive.invalidate_gmail_rest(&account_owned)
                        })?;
                    self.refresh_labels(account, runner.store, Lane::Background, &stop)?;
                    progress("Resyncing Gmail window".into());
                    runner.initial_windowed(true)?;
                },
                Err(error) => return Err(error),
            }
        } else {
            progress("Syncing Gmail headers".into());
            runner.initial_windowed(false)?;
        }

        self.sync_drafts(account, runner.store, blobs, &stop)?;

        let account_owned = account.to_owned();
        runner.store.write_low("reconcile_sent", move |archive| {
            archive.reconcile_sent(&account_owned)
        })?;
        Ok(())
    }
}

fn window_since_timestamp(window_days: u32) -> Option<i64> {
    if window_days > 0 {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        Some(now.saturating_sub(i64::from(window_days) * 86_400))
    } else {
        None
    }
}

struct SyncRunner<'a, 'b, F> {
    client: &'a Client,
    account: &'a str,
    store: &'a mut SyncStore<'b>,
    config: SyncConfig,
    stop: &'a F,
}

impl<F: Fn() -> bool> SyncRunner<'_, '_, F> {
    fn folder_map(&self) -> Result<HashMap<String, i64>> {
        Ok(self
            .store
            .reader()
            .gmail_rest_label_map(self.account)?
            .into_iter()
            .map(|(remote, id, _)| (remote, id))
            .collect())
    }

    /// Headers-first initial/full windowed sync.
    /// Persists the baseline `historyId` before listing so an interrupted sync
    /// resumes against the original cursor, commits `historyId` only after
    /// every page completes, and immediately replays a delta pass from the
    /// baseline so remote changes made during or between attempts are never missed.
    fn initial_windowed(&mut self, refresh_existing: bool) -> Result<()> {
        check_stop(self.stop)?;
        let pending = self
            .store
            .reader()
            .gmail_rest_pending_history(self.account)?;
        let profile = self.client.profile()?;
        let email_address = profile.email_address.clone();
        let baseline_history =
            if !refresh_existing && let Some(saved) = pending.filter(|h| !h.is_empty()) {
                saved
            } else {
                let account = self.account.to_owned();
                let baseline = profile.history_id.clone();
                self.store
                    .write_low("set_gmail_rest_pending_history", move |archive| {
                        archive.set_gmail_rest_pending_history(&account, &baseline)
                    })?;
                profile.history_id.clone()
            };

        let window_since = window_since_timestamp(self.config.window_days);
        let query = window_since.map(|since| format!("after:{since}"));

        let mut ordered_ids: Vec<String> = Vec::new();
        let mut dedup: BTreeSet<String> = BTreeSet::new();

        // Phase 1: list INBOX first within the window for fastest visible mail.
        self.collect_list_ids(
            query.as_deref(),
            Some(LABEL_INBOX),
            false,
            &mut ordered_ids,
            &mut dedup,
        )?;
        // Phase 2: list all remaining messages in the window (including Spam & Trash).
        self.collect_list_ids(query.as_deref(), None, true, &mut ordered_ids, &mut dedup)?;

        let mut folder_map = self.folder_map()?;
        self.sync_metadata_ids(&ordered_ids, &mut folder_map, refresh_existing)?;

        // Commit historyId + windowed sweep atomically only after full completion.
        let account = self.account.to_owned();
        let seen_ids = ordered_ids;
        let baseline_for_commit = baseline_history.clone();
        self.store
            .write_low("checkpoint_gmail_rest_initial", move |archive| {
                archive.checkpoint_gmail_rest(
                    &account,
                    Some(&email_address),
                    &baseline_for_commit,
                    window_since,
                    &[],
                    Some(&seen_ids),
                )
            })?;

        // Replay delta from baseline_history so edits made during an interrupted
        // sync (or concurrently while listing) are applied right away.
        match self.delta(&baseline_history) {
            Ok(()) => Ok(()),
            Err(Error::GmailRest(GmailError::HistoryExpired)) if !refresh_existing => {
                let account_owned = self.account.to_owned();
                self.store
                    .write_low("invalidate_gmail_rest", move |archive| {
                        archive.invalidate_gmail_rest(&account_owned)
                    })?;
                self.initial_windowed(true)
            },
            Err(error) => Err(error),
        }
    }

    /// Backfill older messages when the user expands `sync_window_days`
    /// (including switching to `0` / all mail) while keeping the existing
    /// `historyId` cursor intact.
    fn backfill_older(&mut self, old_since: i64, requested_since: Option<i64>) -> Result<()> {
        check_stop(self.stop)?;
        // Overlap by 1 day on the upper bound so messages near the old cutoff
        // are never missed due to clock skew.
        let upper = old_since.saturating_add(86_400);
        let query = match requested_since {
            Some(new_since) => format!("after:{new_since} before:{upper}"),
            None => format!("before:{upper}"),
        };
        let mut ordered_ids: Vec<String> = Vec::new();
        let mut dedup: BTreeSet<String> = BTreeSet::new();
        self.collect_list_ids(Some(&query), None, true, &mut ordered_ids, &mut dedup)?;
        let mut folder_map = self.folder_map()?;
        self.sync_metadata_ids(&ordered_ids, &mut folder_map, false)?;
        let account = self.account.to_owned();
        self.store
            .write_low("update_gmail_rest_window", move |archive| {
                archive.update_gmail_rest_window(&account, requested_since)
            })?;
        Ok(())
    }

    fn collect_list_ids(
        &self,
        query: Option<&str>,
        label_id: Option<&str>,
        include_spam_trash: bool,
        ordered: &mut Vec<String>,
        dedup: &mut BTreeSet<String>,
    ) -> Result<()> {
        let mut page_token: Option<String> = None;
        loop {
            check_stop(self.stop)?;
            let page = self.client.list_messages(
                query,
                label_id,
                include_spam_trash,
                page_token.as_deref(),
                500,
                Lane::Background,
                self.stop,
            )?;
            for item in page.messages {
                if !item.id.is_empty() && dedup.insert(item.id.clone()) {
                    ordered.push(item.id);
                }
            }
            match page.next_page_token {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => break,
            }
        }
        Ok(())
    }

    /// Incremental delta sync via `users.history.list`.
    fn delta(&mut self, start_history_id: &str) -> Result<()> {
        let mut page_token: Option<String> = None;
        let mut latest_history = start_history_id.to_owned();
        let mut changed_ids: BTreeSet<String> = BTreeSet::new();
        let mut deleted_ids: BTreeSet<String> = BTreeSet::new();

        loop {
            check_stop(self.stop)?;
            let page = self.client.list_history(
                start_history_id,
                page_token.as_deref(),
                500,
                Lane::Background,
                self.stop,
            )?;
            if let Some(hid) = page.history_id.filter(|h| !h.is_empty()) {
                latest_history = hid;
            }
            for record in page.history {
                for added in record.messages_added {
                    deleted_ids.remove(&added.message.id);
                    changed_ids.insert(added.message.id);
                }
                for labeled in record.labels_added {
                    changed_ids.insert(labeled.message.id);
                }
                for unlabeled in record.labels_removed {
                    changed_ids.insert(unlabeled.message.id);
                }
                for removed in record.messages_deleted {
                    changed_ids.remove(&removed.message.id);
                    deleted_ids.insert(removed.message.id);
                }
            }
            match page.next_page_token {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => break,
            }
        }

        let mut folder_map = self.folder_map()?;
        let ids: Vec<String> = changed_ids.into_iter().collect();
        let missing_during_fetch = self.sync_metadata_ids(&ids, &mut folder_map, true)?;
        deleted_ids.extend(missing_during_fetch);

        let deleted: Vec<String> = deleted_ids.into_iter().collect();
        if latest_history != start_history_id || !deleted.is_empty() {
            let account = self.account.to_owned();
            self.store
                .write_low("checkpoint_gmail_rest_delta", move |archive| {
                    archive.checkpoint_gmail_rest(
                        &account,
                        None,
                        &latest_history,
                        None,
                        &deleted,
                        None,
                    )
                })?;
        }
        Ok(())
    }

    /// Fetch `format=metadata` for `ids` in bounded commit chunks.
    /// When `refresh_existing` is false (initial/resumed windowed sync), messages
    /// already present in `Archive` are skipped to make interrupted sync recovery
    /// fast and quota-efficient. Returns any IDs that returned HTTP 404.
    fn sync_metadata_ids(
        &mut self,
        ids: &[String],
        folder_map: &mut HashMap<String, i64>,
        refresh_existing: bool,
    ) -> Result<Vec<String>> {
        let mut not_found = Vec::new();
        let mut attempted_unknown: HashSet<String> = HashSet::new();
        for chunk in ids.chunks(METADATA_BATCH_COMMIT) {
            check_stop(self.stop)?;
            let handles = {
                let account = self.account.to_owned();
                let owned: Vec<String> = chunk.to_vec();
                self.store.write_low("gmail_rest_handles", move |archive| {
                    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
                    archive.gmail_rest_handles(&account, &refs)
                })?
            };
            let mut batch = Vec::with_capacity(chunk.len());
            for (remote_id, handle) in chunk.iter().zip(handles) {
                check_stop(self.stop)?;
                if !refresh_existing && handle.message.is_some() {
                    continue;
                }
                match self
                    .client
                    .get_message_metadata(remote_id, Lane::Background, self.stop)
                {
                    Ok(resource) => {
                        let unknown: Vec<String> = resource
                            .label_ids
                            .iter()
                            .filter(|id| {
                                !folder_map.contains_key(id.as_str())
                                    && !is_non_mailbox_label(id)
                                    && !attempted_unknown.contains(id.as_str())
                            })
                            .cloned()
                            .collect();
                        if !unknown.is_empty() {
                            attempted_unknown.extend(unknown);
                            self.client.refresh_labels(
                                self.account,
                                self.store,
                                Lane::Background,
                                self.stop,
                            )?;
                            *folder_map = self.folder_map()?;
                        }
                        batch.push(to_store_metadata(&resource, handle.uid, folder_map));
                    },
                    Err(GmailError::NotFound) => {
                        not_found.push(remote_id.clone());
                    },
                    Err(error) => return Err(error.into()),
                }
            }
            if !batch.is_empty() {
                let account = self.account.to_owned();
                self.store
                    .write_low("upsert_gmail_rest_metadata", move |archive| {
                        archive.upsert_gmail_rest_metadata(&account, &batch)?;
                        Ok(())
                    })?;
            }
        }
        Ok(not_found)
    }
}
