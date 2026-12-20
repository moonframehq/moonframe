use {
    super::{Client, GraphError, MAX_CONCURRENT_REQUESTS, MAX_MIME_BYTES},
    crate::{Error, Result, Service, store::SyncStore},
    moonmail_core::canonical_keyword,
    moonmail_mime::StalwartParser,
    moonmail_store::{
        Archive, FileBlobs, GraphEmailHandle, GraphFolderState, GraphObservation, IncomingMessage,
        StoredMime,
    },
    serde::Deserialize,
    serde_json::Value,
};

const DELTA_SELECT: &str =
    "id,parentFolderId,isRead,flag,categories,receivedDateTime,isDraft,changeKey";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeltaFlag {
    #[serde(default)]
    flag_status: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeltaMessage {
    id: String,
    #[serde(default)]
    is_read: Option<bool>,
    #[serde(default)]
    flag: Option<DeltaFlag>,
    #[serde(default)]
    categories: Option<Vec<String>>,
    #[serde(default)]
    received_date_time: Option<String>,
    #[serde(default)]
    is_draft: Option<bool>,
    #[serde(default)]
    change_key: Option<String>,
    #[serde(rename = "@removed", default)]
    removed: Option<Value>,
}

impl DeltaMessage {
    fn is_flagged(&self) -> bool {
        self.flag
            .as_ref()
            .and_then(|f| f.flag_status.as_deref())
            .is_some_and(|s| s.eq_ignore_ascii_case("flagged"))
    }
}

#[derive(Deserialize)]
struct DeltaPage {
    #[serde(default)]
    value: Vec<DeltaMessage>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
    #[serde(rename = "@odata.deltaLink")]
    delta_link: Option<String>,
}

fn check_cancel(stop: &impl Fn() -> bool) -> Result<()> {
    if stop() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

impl Client {
    pub fn sync(
        &self,
        account: &str,
        archive: &mut Archive,
        blobs: &FileBlobs,
        progress: impl FnMut(String),
        stop: impl Fn() -> bool,
    ) -> Result<()> {
        let mut store = SyncStore::direct(archive);
        self.sync_store(account, &mut store, blobs, progress, stop)
    }

    pub(crate) fn sync_store(
        &self,
        account: &str,
        store: &mut SyncStore<'_>,
        blobs: &FileBlobs,
        mut progress: impl FnMut(String),
        stop: impl Fn() -> bool,
    ) -> Result<()> {
        check_cancel(&stop)?;
        progress("Refreshing Microsoft Graph folders".into());
        self.refresh_folders(store, account)?;
        match &self.write {
            None => {
                crate::dry_run::record(store, account)?;
            },
            Some(access) => {
                if store.reader().mail_edits_pending(account)? {
                    self.flush_edits(access, account, store, &stop)?;
                    self.flush_deletions(access, account, store, &stop)?;
                }
                self.flush_drafts(access, account, store, blobs, &stop)?;
            },
        }
        let folders = store.reader().graph_folder_map(account)?;
        let mut sync = FolderSync {
            client: self,
            account,
            store,
            blobs,
            stop: &stop,
        };
        for folder in &folders {
            check_cancel(&stop)?;
            progress(format!("Syncing {}", folder.path));
            sync.sync_folder(folder)?;
        }
        self.import_remote_drafts(account, sync.store, blobs, &stop)?;
        let account_owned = account.to_owned();
        sync.store.write_low("reconcile_sent", move |archive| {
            archive.reconcile_sent(&account_owned)
        })?;
        Ok(())
    }

    /// Download raw RFC 5322 MIME bytes for one message via `/me/messages/{id}/$value`.
    pub fn download_mime(&self, message_id: &str) -> super::Result<Vec<u8>> {
        let url = self.endpoint(&["me", "messages", message_id, "$value"])?;
        self.get_bytes(url, MAX_MIME_BYTES, Service::Mail)
    }
}

struct FolderSync<'a, 'b, F> {
    client: &'a Client,
    account: &'a str,
    store: &'a mut SyncStore<'b>,
    blobs: &'a FileBlobs,
    stop: &'a F,
}

impl<F: Fn() -> bool> FolderSync<'_, '_, F> {
    fn sync_folder(&mut self, folder: &GraphFolderState) -> Result<()> {
        if let Some(next_link) = &folder.next_link {
            match self.run_delta(folder, Some(next_link.as_str()), folder.resyncing) {
                Ok(()) => return Ok(()),
                Err(Error::Graph(GraphError::CursorExpired)) => {
                    return self.restart_full_delta(folder);
                },
                Err(error) => return Err(error),
            }
        }
        if let Some(delta_link) = &folder.delta_link {
            match self.run_delta(folder, Some(delta_link.as_str()), false) {
                Ok(()) => return Ok(()),
                Err(Error::Graph(GraphError::CursorExpired)) => {
                    return self.restart_full_delta(folder);
                },
                Err(error) => return Err(error),
            }
        }
        self.restart_full_delta(folder)
    }

    fn restart_full_delta(&mut self, folder: &GraphFolderState) -> Result<()> {
        let account = self.account.to_owned();
        let remote = folder.remote.clone();
        let mailbox = folder.mailbox;
        self.store.write_low("clear_graph_delta", move |archive| {
            archive.clear_graph_delta(&account, &remote)?;
            archive.begin_graph_resync(mailbox)
        })?;
        self.run_delta(folder, None, true)
    }

    fn run_delta(
        &mut self,
        folder: &GraphFolderState,
        existing_link: Option<&str>,
        resyncing: bool,
    ) -> Result<()> {
        let mut next_url = match existing_link {
            Some(link) => Some(self.client.resolve_link(link)?),
            None => {
                let mut url = self.client.endpoint(&[
                    "me",
                    "mailFolders",
                    &folder.remote,
                    "messages",
                    "delta",
                ])?;
                url.query_pairs_mut()
                    .append_pair("$select", DELTA_SELECT)
                    .append_pair("$top", "50");
                Some(url)
            },
        };
        let mut pages = 0usize;
        while let Some(url) = next_url.take() {
            check_cancel(self.stop)?;
            pages += 1;
            let page: DeltaPage = self.client.get_json(url, Service::Mail)?;
            let mut live = Vec::new();
            let mut live_ids = Vec::new();
            let mut removed = Vec::new();
            for item in page.value {
                if item.id.is_empty() {
                    return Err(GraphError::Protocol("delta message missing id").into());
                }
                if item.removed.is_some() {
                    removed.push(item.id);
                } else {
                    if resyncing {
                        live_ids.push(item.id.clone());
                    }
                    live.push(item);
                }
            }
            self.apply_page(folder, &live, &removed)?;
            if let Some(link) = page.next_link {
                // Validate same-origin before persisting the resumable cursor.
                let resolved = self.client.resolve_link(&link)?;
                let mailbox = folder.mailbox;
                let link_owned = link.clone();
                self.store
                    .write_low("save_graph_page_cursor", move |archive| {
                        archive.save_graph_page_cursor(mailbox, &link_owned, resyncing, &live_ids)
                    })?;
                if pages >= self.client.max_delta_pages {
                    // Yield so other folders sync in this pass; the next pass
                    // resumes seamlessly from the saved @odata.nextLink.
                    return Ok(());
                }
                next_url = Some(resolved);
            } else {
                let link = page.delta_link.as_deref().ok_or(GraphError::Protocol(
                    "delta response missing @odata.deltaLink",
                ))?;
                let _ = self.client.resolve_link(link)?;
                let account = self.account.to_owned();
                let mailbox = folder.mailbox;
                let remote_folder = folder.remote.clone();
                let link_owned = link.to_owned();
                self.store
                    .write_low("finish_graph_folder_delta", move |archive| {
                        archive.finish_graph_folder_delta(
                            &account,
                            mailbox,
                            &remote_folder,
                            &link_owned,
                            resyncing,
                            &live_ids,
                        )
                    })?;
                return Ok(());
            }
        }
        Ok(())
    }

    fn apply_page(
        &mut self,
        folder: &GraphFolderState,
        live: &[DeltaMessage],
        removed: &[String],
    ) -> Result<()> {
        if live.is_empty() && removed.is_empty() {
            return Ok(());
        }
        let ids: Vec<String> = live.iter().map(|m| m.id.clone()).collect();
        let handles = {
            let account = self.account.to_owned();
            let ids_for_write = ids.clone();
            self.store
                .write_low("graph_email_handles", move |archive| {
                    let refs: Vec<&str> = ids_for_write.iter().map(String::as_str).collect();
                    archive.graph_email_handles(&account, &refs)
                })?
        };
        let mut observations = Vec::new();
        let mut remaining = live;
        let mut handle_slice = handles.as_slice();
        while !remaining.is_empty() {
            check_cancel(self.stop)?;
            let count = remaining.len().min(MAX_CONCURRENT_REQUESTS);
            let (window, rest) = remaining.split_at(count);
            let (cur_handles, next_handles) = handle_slice.split_at(count);
            remaining = rest;
            handle_slice = next_handles;
            let prepared = self.download_missing_window(window, cur_handles)?;
            for ((msg, handle), downloaded) in window.iter().zip(cur_handles).zip(prepared) {
                check_cancel(self.stop)?;
                let seen = msg.is_read.unwrap_or(false);
                let flagged = msg.is_flagged();
                let keywords: Vec<String> = msg
                    .categories
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|c| canonical_keyword(c))
                    .collect();
                if let Some(message) = handle.message {
                    if let Some(raw) = downloaded {
                        let account = self.account.to_owned();
                        let remote = msg.id.clone();
                        let change_key = msg.change_key.clone();
                        self.store
                            .write_low("refresh_graph_draft_content", move |archive| {
                                archive.refresh_graph_draft_content(
                                    &account,
                                    &remote,
                                    message,
                                    raw,
                                    change_key.as_deref(),
                                )
                            })?;
                    }
                    observations.push(GraphObservation {
                        remote: msg.id.clone(),
                        message,
                        uid: handle.uid,
                        seen,
                        flagged,
                        keywords,
                        is_draft: msg.is_draft,
                    });
                } else if let Some(raw) = downloaded {
                    let received_at = msg
                        .received_date_time
                        .as_deref()
                        .and_then(|s| {
                            time::OffsetDateTime::parse(
                                s,
                                &time::format_description::well_known::Rfc3339,
                            )
                            .ok()
                        })
                        .map_or(0, time::OffsetDateTime::unix_timestamp);
                    let account = self.account.to_owned();
                    let mailbox = folder.mailbox;
                    let origin = format!("graph:{}", msg.id);
                    let uid = handle.uid;
                    let kw = keywords.clone();
                    let remote_for_ck = msg.id.clone();
                    let change_key = msg.change_key.clone();
                    let is_draft = msg.is_draft == Some(true);
                    let id = self.store.write_low("graph_ingest", move |archive| {
                        let id = archive.ingest_stored_with_keywords(
                            IncomingMessage {
                                account: &account,
                                mailbox,
                                origin: &origin,
                                epoch: 0,
                                uid: Some(uid),
                                seen,
                                starred: flagged,
                                received_at,
                                raw,
                            },
                            &kw,
                        )?;
                        if is_draft {
                            archive.record_graph_draft_change_key(
                                &account,
                                &remote_for_ck,
                                change_key.as_deref(),
                                false,
                            )?;
                        }
                        Ok(id)
                    })?;
                    observations.push(GraphObservation {
                        remote: msg.id.clone(),
                        message: id,
                        uid,
                        seen,
                        flagged,
                        keywords,
                        is_draft: msg.is_draft,
                    });
                }
            }
        }
        let account = self.account.to_owned();
        let mailbox = folder.mailbox;
        let remote_folder = folder.remote.clone();
        let removed_owned = removed.to_vec();
        self.store.write_low("observe_graph_page", move |archive| {
            archive.observe_graph_folder_delta(
                &account,
                mailbox,
                &remote_folder,
                &observations,
                &removed_owned,
                None,
                None,
            )
        })?;
        Ok(())
    }

    fn download_missing_window(
        &self,
        window: &[DeltaMessage],
        handles: &[GraphEmailHandle],
    ) -> Result<Vec<Option<StoredMime>>> {
        let missing_count = window
            .iter()
            .zip(handles)
            .filter(|(msg, handle)| needs_mime_download(msg, handle))
            .count();
        let fetch_one = |msg: &DeltaMessage| -> Result<Option<StoredMime>> {
            match self.client.download_mime(&msg.id) {
                Ok(raw) => Ok(Some(StoredMime::prepare(
                    &StalwartParser::default(),
                    self.blobs,
                    &raw,
                )?)),
                // A message deleted between delta enumeration and `$value` fetch
                // will be reconciled by the next delta.
                Err(GraphError::NotFound) => Ok(None),
                Err(error) => Err(error.into()),
            }
        };
        if missing_count < 2 {
            return window
                .iter()
                .zip(handles)
                .map(|(msg, handle)| {
                    if needs_mime_download(msg, handle) {
                        fetch_one(msg)
                    } else {
                        Ok(None)
                    }
                })
                .collect();
        }
        std::thread::scope(|scope| {
            let mut jobs = Vec::with_capacity(window.len());
            for (msg, handle) in window.iter().zip(handles) {
                let job = if needs_mime_download(msg, handle) {
                    Some(std::thread::Builder::new().spawn_scoped(scope, || fetch_one(msg))?)
                } else {
                    None
                };
                jobs.push(job);
            }
            let results: Vec<Result<Option<StoredMime>>> = jobs
                .into_iter()
                .map(|job| match job {
                    Some(handle) => handle
                        .join()
                        .unwrap_or(Err(Error::Invalid("Graph download worker panicked"))),
                    None => Ok(None),
                })
                .collect();
            results.into_iter().collect()
        })
    }
}

fn needs_mime_download(msg: &DeltaMessage, handle: &GraphEmailHandle) -> bool {
    handle.message.is_none()
        || (msg.is_draft == Some(true)
            && (msg.change_key.is_none() || msg.change_key != handle.change_key))
}
