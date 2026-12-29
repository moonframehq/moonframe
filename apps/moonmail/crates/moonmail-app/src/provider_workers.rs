use crate::provider::*;

impl Mail {
    pub(crate) fn push_sync_slice(&self) {
        if let Some(slice) = &self.sync_slice {
            slice.update(crate::sync_slice::SyncStatusSnapshot {
                status: self.status.clone(),
                syncing: self.workers.running(),
                sync_active: self.workers.active(),
                sync_schedule: self.workers.label(),
                account_sync_status: self.workers.details(),
                busy: self.job.is_some(),
            });
        }
    }

    pub(super) fn archive(&self) -> Result<&Archive> {
        self.archive.as_ref().context("Archive is starting")
    }

    /// Return the fully loaded detail for the currently selected message.
    ///
    /// When `ReaderWorker` is active, `self.selected` initially holds a
    /// lightweight placeholder (`blob.is_empty()`) so clicks never block on
    /// blob/MIME/HTML work. Body-dependent actions (Reply, Forward, Raw/HTML
    /// source, Zoom) call this helper so they always receive the real message
    /// text, HTML, and blob instead of an empty placeholder.
    pub(crate) fn loaded_selected(&self) -> Result<MailDetail> {
        let detail = self.selected.as_ref().context("Select a message")?;
        if !detail.blob.is_empty() {
            return Ok(detail.clone());
        }
        Ok(self.archive()?.detail(detail.summary.id)?)
    }

    /// Ensure `self.archive`'s connection-local `temp.search_matches` table is
    /// populated for the active search/saved-search predicate.
    ///
    /// Interactive search pages run off-thread on `moonmail-search-reader`, but
    /// secondary navigation queries (`previous_page`, `seek_message`, expanded
    /// thread pages, and saved-search `partition_page`) read from `self.archive`
    /// and call this helper on demand.
    pub(crate) fn ensure_prepared_search(&mut self) -> Result<()> {
        if !self.query.search_matches || self.search.trim().is_empty() {
            return Ok(());
        }
        let key = (self.search.clone(), self.saved_predicate.clone());
        if self.prepared_search.as_ref() == Some(&key) {
            return Ok(());
        }
        let predicate = match &self.saved_predicate {
            Some(predicate) => predicate.clone(),
            None => moonmail_search::parse_query(&self.search)?,
        };
        self.archive
            .as_mut()
            .context("Archive is starting")?
            .prepare_predicate_with_session(
                self.index.as_ref().context("Index is starting")?,
                self.session_search.lock().index.as_ref(),
                &predicate,
            )?;
        self.prepared_search = Some(key);
        Ok(())
    }

    pub(crate) fn writer_handle(&self) -> Result<ArchiveWriterHandle> {
        self.writer_handle
            .clone()
            .context("Archive writer is starting")
    }

    /// Execute an interactive user mutation on the strict high-priority lane
    /// of the single in-process `ArchiveWriter` thread.
    ///
    /// Advances `outside.version` when no concurrent writer committed alongside
    /// us so `outside_changes()` does not mistake our own commit for an outside
    /// client edit.
    pub(crate) fn write_high<T, F>(&mut self, label: &'static str, op: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Archive) -> moonmail_store::Result<T> + Send + 'static,
    {
        let handle = self.writer_handle()?;
        let before_gen = handle.generation();
        let before_dv = self
            .archive
            .as_ref()
            .and_then(|archive| archive.data_version().ok());
        let result = handle.write_high_labeled(label, op)?;
        if !matches!(
            label,
            "record_attachments"
                | "cache_reply_headers"
                | "save_draft"
                | "discard_draft"
                | "save_draft_attachments"
                | "save_identity"
                | "delete_identity"
                | "save_search"
                | "delete_search"
                | "set_search_partition"
                | "save_keyword_rule"
                | "delete_keyword_rule"
                | "folder_sync"
                | "set_mute_archives"
                | "expire_request"
                | "settle_request"
                | "deny_agent_request"
                | "settle_agent_send"
                | "settle_protected_send"
                | "save_unsubscribe_draft"
                | "reply_zero_sync_dirty"
                | "reindex"
        ) {
            self.related_cache.invalidate();
            self.related_dirty = true;
            if label != "select_mark_read" {
                self.reader_cache.invalidate_all();
            }
        }
        let after_gen = handle.generation();
        if before_dv == Some(self.outside.version)
            && after_gen == before_gen + 1
            && let Some(after_dv) = self
                .archive
                .as_ref()
                .and_then(|archive| archive.data_version().ok())
        {
            self.outside.version = after_dv;
        }
        Ok(result)
    }

    #[cfg(test)]
    pub(crate) fn attach_test_archive(&mut self, archive: Archive) -> Result<()> {
        let writer = ArchiveWriter::from_archive(archive)?;
        self.writer_handle = Some(writer.handle());
        self.writer = Some(writer);
        self.archive = Some(Archive::open_read_only_searchable(&self.root)?);
        Ok(())
    }

    pub(super) fn refresh(&mut self) -> Result<()> {
        if self.refresh_page()? {
            return Ok(());
        }
        self.count_scope()
    }

    /// Refresh the current list page. Returns `true` when an async search or
    /// saved-search change already scheduled `count_scope()`.
    fn refresh_page(&mut self) -> Result<bool> {
        if let Some(id) = self.active_saved_search {
            let resolved = match self.archive()?.resolve_search(id) {
                Ok(resolved) => Some(resolved),
                Err(moonmail_store::Error::NotFound) => {
                    self.active_saved_search = None;
                    self.saved_predicate = None;
                    self.partition_selection = None;
                    self.partition_panel = false;
                    self.search.clear();
                    self.query.search_matches = false;
                    self.prepared_search = None;
                    None
                },
                Err(error) => return Err(error.into()),
            };
            if let Some((saved, mut predicate)) = resolved {
                let field = self.archive()?.search_partition(id)?;
                let partition = self
                    .partition_selection
                    .clone()
                    .filter(|(selected, _)| field == Some(*selected));
                if let Some((field, value)) = &partition {
                    predicate =
                        moonmail_core::MailPredicate::All(vec![predicate, field.predicate(value)]);
                }
                if self.saved_predicate.as_ref() != Some(&predicate) || self.search != saved.source
                {
                    let panel = self.partition_panel;
                    let result = self.set_search(saved.source, Some(predicate), false);
                    self.active_saved_search = Some(id);
                    self.partition_selection = partition;
                    self.partition_panel = panel;
                    return result.map(|()| true);
                }
            }
        }
        if self.search.trim().is_empty() {
            self.query.search_matches = false;
            if let Some(worker) = &self.background {
                self.search_generation = self.search_generation.wrapping_add(1);
                worker.cancel_search(self.search_generation);
            }
        } else {
            let predicate = match &self.saved_predicate {
                Some(predicate) => predicate.clone(),
                None => moonmail_search::parse_query(&self.search)?,
            };
            self.query.search_matches = true;
            let key = (self.search.clone(), self.saved_predicate.clone());
            if self.background.is_some() && self.prepared_search.as_ref() != Some(&key) {
                self.dispatch_async_search(predicate, false)?;
                return Ok(true);
            }
            if let Some(worker) = &self.background {
                self.search_generation = self.search_generation.wrapping_add(1);
                worker.cancel_search(self.search_generation);
            }
            self.ensure_prepared_search()?;
        }
        let start = std::time::Instant::now();
        self.page_generation = self.page_generation.wrapping_add(1);
        self.page = fetch_page(self.archive()?, &self.query, self.page_size)?;
        crate::perf::reader("refresh.page", start);
        if self.query.search_matches && self.background.is_some() {
            let scope = self.archive()?.count(&self.query, mailboxes::COUNT_CAP)?;
            self.apply_search_scope(self.search_generation, scope);
        }
        self.mark_list_dirty();
        self.expanded
            .retain(|id, _| self.page.rows.iter().any(|row| row.id == *id));
        self.request_related();
        Ok(false)
    }

    /// Re-reads the main list after a write from elsewhere (sync, Maildir,
    /// msgvault, List-Id backfill). The page is read on `moonmail-pages` and
    /// applied when it arrives, so the UI thread never scans the folder.
    /// Searches keep their prepared per-connection matches and refresh inline.
    /// Returns whether the page was queued, so publishing can wait for it.
    pub(super) fn refresh_in_background(&mut self) -> Result<bool> {
        let searching = !self.search.trim().is_empty() || self.active_saved_search.is_some();
        if searching || self.background.is_none() {
            return self.refresh().map(|()| false);
        }
        self.page_generation = self.page_generation.wrapping_add(1);
        let sent = self.background.as_ref().is_some_and(|worker| {
            worker.page(self.page_generation, self.query.clone(), self.page_size)
        });
        if !sent {
            tracing::warn!("page worker stopped; refreshing inline");
            self.background = None;
            return self.refresh().map(|()| false);
        }
        self.request_related();
        self.count_scope()?;
        Ok(true)
    }

    pub(crate) fn dispatch_async_search(
        &mut self,
        predicate: moonmail_core::MailPredicate,
        retarget_reader: bool,
    ) -> Result<()> {
        if !self.expanded.is_empty() || self.partition_panel {
            self.ensure_prepared_search()?;
        }
        if let Some(worker) = &self.background {
            self.search_generation = self.search_generation.wrapping_add(1);
            let request = background::SearchRequest {
                generation: self.search_generation,
                predicate,
                query: self.query.clone(),
                limit: self.page_size,
                retarget_reader,
            };
            if worker.search(request) {
                self.request_related();
                return self.count_scope();
            }
            tracing::warn!("search reader stopped; searching inline");
            self.background = None;
        }
        self.refresh()
    }

    /// Start background query, interactive search reader, message reader,
    /// smart-count, backfill, and FTS5 indexing threads.
    /// On failure, affected work falls back inline.
    pub(crate) fn start_background(&mut self) {
        let Some(writer) = self.writer_handle.clone() else {
            tracing::warn!("archive writer unavailable; background workers not started");
            return;
        };
        match crate::search_worker::SearchIndexer::start(self.root.clone(), writer.clone()) {
            Ok(indexer) => {
                // Switch provider:mail's own search.sqlite3 handle to strictly read-only
                // so `SearchIndexer` owns the single RW connection to search.sqlite3.
                self.index = None;
                match SqliteIndex::open_read_only(self.root.join("search.sqlite3")) {
                    Ok(ro) => self.index = Some(ro),
                    Err(error) => {
                        tracing::warn!(%error, "could not reopen search.sqlite3 read-only");
                    },
                }
                self.search_indexer = Some(indexer);
            },
            Err(error) => {
                tracing::warn!(%error, "search indexer did not start; indexing inline");
            },
        }
        match background::Worker::start(
            self.root.clone(),
            writer,
            self.session_search.clone(),
            Arc::clone(&self.wake),
        ) {
            Ok(worker) => self.background = Some(worker),
            Err(error) => tracing::warn!(%error, "query worker did not start; querying inline"),
        }
        match crate::reader_worker::ReaderWorker::start(
            self.root.clone(),
            self.reader_cache.clone(),
            Arc::clone(&self.wake),
        ) {
            Ok(worker) => self.reader_worker = Some(worker),
            Err(error) => tracing::warn!(%error, "reader worker did not start; loading inline"),
        }
    }

    /// Wake background index/smart-count/backfill workers after archive mutations.
    pub(crate) fn wake_background_workers(&self) {
        if let Some(indexer) = &self.search_indexer {
            indexer.wake();
        }
        if let Some(worker) = &self.background {
            worker.wake_smart_counts();
            worker.wake_backfill();
        }
    }

    /// Poll finished batches from the dedicated `SearchIndexer` thread.
    /// Only triggers a list refresh when an active search or saved search is open.
    pub(super) fn poll_search_indexer(&mut self) -> bool {
        let Some(indexer) = &self.search_indexer else {
            return false;
        };
        let events: Vec<_> = indexer.events.try_iter().collect();
        let mut refresh_active_search = false;
        let mut indexed = false;
        for event in events {
            match event {
                crate::search_worker::IndexerEvent::Indexed => {
                    indexed = true;
                    self.prepared_search = None;
                    if !self.search.trim().is_empty() || self.active_saved_search.is_some() {
                        refresh_active_search = true;
                    }
                },
                crate::search_worker::IndexerEvent::Error(error) => {
                    self.error = error;
                    refresh_active_search = true;
                },
            }
        }
        if indexed && let Some(worker) = &self.background {
            worker.wake_smart_counts();
        }
        refresh_active_search
    }

    /// Apply finished background queries. Returns whether the view changed;
    /// the caller republishes without refreshing, which would ask again.
    pub(super) fn poll_background(&mut self) -> Result<bool> {
        let Some(worker) = &self.background else {
            return Ok(false);
        };
        let replies: Vec<_> = worker.replies.try_iter().collect();
        let mut changed = false;
        for reply in replies {
            match reply {
                background::Reply::Counts {
                    generation,
                    scope,
                    result,
                } => {
                    changed |= self.apply_counts(generation, scope, result);
                },
                background::Reply::Related { generation, result } => {
                    changed |= self.apply_related(generation, result);
                },
                background::Reply::Search {
                    generation,
                    retarget_reader,
                    result,
                } => {
                    if generation != self.search_generation {
                        continue;
                    }
                    match result {
                        Ok((page, scope)) => {
                            self.page_generation = self.page_generation.wrapping_add(1);
                            self.page = page;
                            self.mark_list_dirty();
                            self.scroll_to_edge();
                            self.apply_search_scope(generation, scope);
                            self.expanded
                                .retain(|id, _| self.page.rows.iter().any(|row| row.id == *id));
                            if !self.expanded.is_empty() || self.partition_panel {
                                self.ensure_prepared_search()?;
                            }
                            if retarget_reader {
                                self.retarget_reader();
                            }
                            changed = true;
                        },
                        Err(error) => {
                            self.error = error;
                            changed = true;
                        },
                    }
                },
                background::Reply::Page { generation, result } => {
                    if generation != self.page_generation {
                        continue;
                    }
                    match result {
                        Ok(page) => {
                            self.page = page;
                            self.mark_list_dirty();
                            self.expanded
                                .retain(|id, _| self.page.rows.iter().any(|row| row.id == *id));
                        },
                        Err(error) => self.error = error,
                    }
                    changed = true;
                },
                background::Reply::Folders { generation, result } => {
                    changed |= self.apply_folders(generation, result);
                },
                background::Reply::SmartCounts(counts) => {
                    changed |= self.apply_smart_counts(counts);
                },
                background::Reply::ListsBackfilled => changed |= self.lists_backfilled()?,
            }
        }
        Ok(changed)
    }

    /// Apply a loaded message (from `moonmail-reader` or the neighbor prefetch cache).
    fn apply_loaded_message(
        &mut self,
        mut loaded: crate::reader_worker::LoadedMessage,
    ) -> Result<()> {
        let id = loaded.detail.summary.id;
        // Refresh live summary before applying so a flag/unread mutation made
        // while loading or prefetching is never overwritten by an older snapshot.
        let Some(fresh_summary) = self.archive()?.live_summary(id)? else {
            self.clear_reader();
            return Ok(());
        };
        loaded.detail.summary = fresh_summary;
        let switching = self
            .loaded_selected
            .as_ref()
            .is_none_or(|current| current.summary.id != id);
        if switching {
            self.image_state.reset();
            self.body_fetch.cancel();
            if !self.reader_view_dirty {
                self.reset_reader_view();
            }
        }
        // Clear any previous notice before applying inspection so any
        // attachment, header, or embedded-image warning is preserved.
        self.view.set_notice("");
        if self.apply_inspection(
            id,
            Some(loaded.detail.summary.attachments),
            loaded.inspection,
        ) && let Some(fresh_summary) = self.archive()?.live_summary(id)?
        {
            loaded.detail.summary = fresh_summary;
        }
        if loaded.detail.blob.is_empty() {
            let _ = self.request_gmail_rest_body(id);
        } else {
            self.body_fetch.cancel();
        }
        if self.security.view(&loaded.detail).is_none() {
            self.security.reset();
        }
        if self.reader_view_dirty || self.security.view(&loaded.detail).is_some() {
            self.prepare_reader(&loaded.detail)?;
        } else {
            let revision = self.reader_revision.wrapping_add(1);
            match loaded.document {
                crate::reader_worker::PreparedDocument::Native(mut pages) => {
                    pages.revision = revision;
                    self.documents.replace(pages);
                    self.web_documents.replace(Default::default());
                    self.plain_url.clear();
                    self.html_url.clear();
                },
                crate::reader_worker::PreparedDocument::Webkit {
                    style,
                    plain_fragment,
                    rich_fragment,
                } => {
                    self.web_documents.replace(moonframe::WebDocumentPages {
                        revision,
                        style,
                        plain: Some(Arc::clone(&plain_fragment)),
                        rich: rich_fragment.clone(),
                    });
                    if self.use_warm_webkit() {
                        self.plain_url.clear();
                        self.html_url.clear();
                    } else {
                        // All reader HTML file writes stay serialized on
                        // `provider:mail` after generation checks so canceled
                        // background loads can never overwrite the active file.
                        let font = self.reader_font();
                        let directory = self
                            .reader_dir
                            .as_ref()
                            .context("Reader directory is missing")?
                            .path();
                        let web = |alternative| crate::reader_backend::WebKit {
                            directory,
                            alternative,
                            revision,
                        };
                        use crate::reader_backend::ReaderBackend;
                        self.plain_url = web("plain").prepare(&plain_fragment, &font)?;
                        self.html_url = rich_fragment
                            .as_deref()
                            .map(|s| web("message").prepare(s, &font))
                            .transpose()?
                            .unwrap_or_default();
                    }
                    self.documents.replace(Default::default());
                },
            }
            self.reader_revision = revision;
        }
        self.reader_view_dirty = false;
        let security = match loaded.original {
            Some(raw) => self.start_security_with(&loaded.detail, false, raw),
            None => self.start_security(&loaded.detail, false),
        };
        if let Err(error) = security {
            tracing::warn!(error = %error, "security check did not start");
        }
        self.loaded_selected = Some(loaded.detail.clone());
        self.selected = Some(loaded.detail);
        self.reader_links = loaded.links;
        self.auto_load_images();
        self.reader_images.clear();
        Ok(())
    }

    /// Prefetch up to 8 adjacent messages around `id` on dedicated background
    /// read-only connections so J/K/Up/Down navigation renders on the next frame.
    fn schedule_neighbor_prefetch(&mut self, id: MessageId) {
        let Some(index) = self.page.rows.iter().position(|row| row.id == id) else {
            return;
        };
        let neighbors = crate::reader_cache::neighbor_ids(&self.page.rows, index, 8);
        if neighbors.is_empty() {
            return;
        }
        self.prefetch_related(&neighbors);
        let Some(worker) = &self.reader_worker else {
            return;
        };
        let font = self.reader_font();
        let search_terms = self.search_terms();
        let renderer = self.preferences.reader_renderer;
        let ids: Vec<MessageId> = neighbors
            .into_iter()
            .filter(|&neighbor_id| {
                let key = crate::reader_cache::ReaderCacheKey::new(
                    neighbor_id,
                    renderer,
                    &font,
                    search_terms.clone(),
                );
                !self.reader_cache.contains(&key)
            })
            .collect();
        if !ids.is_empty() {
            worker.prefetch(crate::reader_worker::PrefetchBatch {
                epoch: self.reader_cache.epoch(),
                ids,
                renderer,
                font,
                search_terms,
            });
        }
    }

    /// Finalize anchor, unread-flag patching, Correspondence lookup, and
    /// neighbor prefetch without running a full SQLite page query on ordinary
    /// selection moves.
    fn finish_selection(
        &mut self,
        id: MessageId,
        anchor: bool,
        was_unread: bool,
        recount: bool,
    ) -> Result<()> {
        if anchor {
            if self.anchor != Some(id) {
                self.related_before = None;
            }
            self.anchor = Some(id);
        }
        self.schedule_neighbor_prefetch(id);
        let unread_list = self.query.unread_only || self.query.filter == ViewFilter::Unread;
        if was_unread && self.query.search_matches && self.background.is_some() {
            let predicate = match &self.saved_predicate {
                Some(predicate) => predicate.clone(),
                None => moonmail_search::parse_query(&self.search)?,
            };
            return self.dispatch_async_search(predicate, false);
        }
        let in_page = self.page.rows.iter().any(|row| row.id == id);
        if was_unread && (unread_list || self.query.threaded || !in_page) {
            let counted = self.refresh_page()?;
            if recount && !counted {
                self.count_scope()?;
            }
            return Ok(());
        }
        if was_unread {
            self.patch_row_unread(id, false);
            self.request_related();
            if recount {
                self.count_scope()?;
            }
            return Ok(());
        }
        self.request_related();
        Ok(())
    }

    /// Apply finished async message loads from `moonmail-reader`. Drops stale
    /// replies superseded by a newer click.
    pub(crate) fn poll_reader(&mut self) -> Result<bool> {
        let Some(worker) = &self.reader_worker else {
            return Ok(false);
        };
        let replies: Vec<_> = worker.replies.try_iter().collect();
        let mut changed = false;
        for reply in replies {
            if reply.generation != self.reader_generation {
                continue;
            }
            changed = true;
            self.reader_pending_gen = None;
            match reply.result {
                Ok(loaded) => self.apply_loaded_message(loaded)?,
                Err(error) => {
                    self.view.set_notice("");
                    self.error = error;
                },
            }
        }
        Ok(changed)
    }

    pub(super) fn index_pending(&mut self) -> Result<bool> {
        let (Some(archive), Some(index), Some(writer)) =
            (&self.archive, &mut self.index, &self.writer_handle)
        else {
            return Ok(false);
        };
        // A failed journal acknowledgment can still follow a successful index
        // commit, so discard the cached match set on errors as well.
        let result = crate::local::index_batch_with_writer(&self.root, archive, writer, index);
        if !matches!(result, Ok(false)) {
            self.prepared_search = None;
        }
        result
    }

    pub(super) fn select(&mut self, id: MessageId, anchor: bool) -> Result<()> {
        let mut laps = crate::perf::Laps::new("select").detail(format!("message {}", id.0));
        let result = self.select_inner(id, anchor, &mut laps);
        laps.lap("refresh");
        result
    }

    fn select_inner(
        &mut self,
        id: MessageId,
        anchor: bool,
        laps: &mut crate::perf::Laps,
    ) -> Result<()> {
        let mut was_unread = false;
        let mut recount = false;
        if self.preferences.mark_read
            && self.archive()?.has_unread(id)?
            && !self.archive()?.has_pending_move(id)?
            && let Some(change) =
                self.write_high("select_mark_read", move |archive| archive.mark_opened(id))?
        {
            was_unread = true;
            recount = !self.counted_read(id, &change);
            self.flush_messages(&[id])?;
        }
        laps.lap("mark read");
        if self.reader_worker.is_some() {
            let mut summary = self
                .page
                .rows
                .iter()
                .find(|row| row.id == id)
                .cloned()
                .or_else(|| {
                    self.archive
                        .as_ref()
                        .and_then(|a| a.live_summary(id).ok())
                        .flatten()
                })
                .context("Message not found")?;
            if self.preferences.mark_read {
                summary.unread = false;
            }
            let font = self.reader_font();
            let search_terms = self.search_terms();
            let cache_key = crate::reader_cache::ReaderCacheKey::new(
                id,
                self.preferences.reader_renderer,
                &font,
                search_terms.clone(),
            );
            if !self.reader_view_dirty
                && let Some(cached) = self.reader_cache.get(&cache_key)
            {
                self.reader_generation = self.reader_generation.wrapping_add(1);
                self.reader_pending_gen = None;
                if let Some(worker) = &self.reader_worker {
                    worker.cancel(self.reader_generation);
                }
                let document = match cached.document {
                    crate::reader_cache::CachedDocument::Native(pages) => {
                        crate::reader_worker::PreparedDocument::Native(pages)
                    },
                    crate::reader_cache::CachedDocument::Webkit { style, plain, rich } => {
                        crate::reader_worker::PreparedDocument::Webkit {
                            style,
                            plain_fragment: plain,
                            rich_fragment: rich,
                        }
                    },
                };
                self.apply_loaded_message(crate::reader_worker::LoadedMessage {
                    detail: cached.detail,
                    links: cached.links,
                    original: cached.original,
                    inspection: cached.inspection,
                    document,
                })?;
                laps.lap("reader cache hit");
                return self.finish_selection(id, anchor, was_unread, recount);
            }
            if self
                .selected
                .as_ref()
                .is_none_or(|current| current.summary.id != id)
            {
                self.attachments.clear();
                self.attachment_message = None;
            }
            self.selected = Some(MailDetail {
                summary,
                text: String::new(),
                html: None,
                blob: String::new(),
                rfc_message_id: None,
                header_date: None,
                received_at: None,
            });
            self.reader_generation = self.reader_generation.wrapping_add(1);
            self.reader_pending_gen = Some(self.reader_generation);
            self.reader_view_dirty = false;
            let request = crate::reader_worker::ReaderRequest {
                generation: self.reader_generation,
                epoch: self.reader_cache.epoch(),
                id,
                renderer: self.preferences.reader_renderer,
                font,
                search_terms,
            };
            let dispatched = self
                .reader_worker
                .as_ref()
                .is_some_and(|worker| worker.request(request));
            if dispatched {
                laps.lap("dispatch reader");
                return self.finish_selection(id, anchor, was_unread, recount);
            }
            tracing::warn!("reader worker stopped; loading inline");
            self.reader_worker = None;
        }
        let detail = self.archive()?.detail(id)?;
        laps.lap("detail");
        let shown = self.security.view(&detail);
        let effective = shown.as_ref().unwrap_or(&detail);
        let links = crate::reader_resources::links(&effective.text, effective.html.as_deref())?;
        if self
            .selected
            .as_ref()
            .is_none_or(|current| current.summary.id != id)
        {
            self.image_state.reset();
            self.body_fetch.cancel();
            self.reset_reader_view();
        }
        laps.lap("links");
        let raw = self.read_original(&detail);
        laps.lap("read original");
        let original = raw.as_ref().ok().cloned();
        self.inspect_message(&detail, raw);
        if detail.blob.is_empty() {
            let _ = self.request_gmail_rest_body(id);
        } else {
            self.body_fetch.cancel();
        }
        laps.lap("inspect");
        if self.security.view(&detail).is_none() {
            self.security.reset();
        }
        self.prepare_reader(&detail)?;
        laps.lap("prepare reader");
        let security = match original {
            Some(raw) => self.start_security_with(&detail, false, raw),
            None => self.start_security(&detail, false),
        };
        if let Err(error) = security {
            tracing::warn!(error = %error, "security check did not start");
        }
        laps.lap("security");
        self.loaded_selected = Some(detail.clone());
        self.selected = Some(detail);
        self.reader_pending_gen = None;
        self.reader_links = links;
        self.auto_load_images();
        self.reader_images.clear();
        self.finish_selection(id, anchor, was_unread, recount)
    }

    pub(super) fn clear_reader(&mut self) {
        self.reader_generation = self.reader_generation.wrapping_add(1);
        self.reader_pending_gen = None;
        self.reader_view_dirty = false;
        if let Some(worker) = &self.reader_worker {
            worker.cancel(self.reader_generation);
        }
        self.selected = None;
        self.loaded_selected = None;
        self.image_state.reset();
        self.body_fetch.cancel();
        self.reset_reader_view();
        self.attachments.clear();
        self.attachment_message = None;
        self.reader_links = Default::default();
        self.reader_images.clear();
        self.security.reset();
        self.documents.replace(Default::default());
        self.web_documents.replace(Default::default());
        self.html_url.clear();
        self.plain_url.clear();
    }
}
