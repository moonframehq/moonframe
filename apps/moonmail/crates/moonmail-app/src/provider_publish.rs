use crate::provider::*;

impl Mail {
    #[cfg(any(test, feature = "capture"))]
    pub(super) fn snapshot(&self) -> Result<serde_json::Value> {
        self.snapshot_with_related(self.related_page()?, true)
    }

    fn snapshot_with_related(
        &self,
        related: Option<moonmail_core::RelatedPage>,
        include_rows: bool,
    ) -> Result<serde_json::Value> {
        let mut laps = crate::perf::Laps::new("snapshot");
        let archive = self.archive()?;
        let outbox = archive.outbox_view(self.outbox_before, 50, self.outbox_show_history)?;
        laps.lap("outbox");
        let mailboxes = self.sidebar_mailboxes()?;
        laps.lap("mailboxes");
        let list_key = self.compute_list_key();
        let rows = if include_rows {
            self.listing()?
        } else {
            Vec::new()
        };
        let cached_related_len = moonframe::ListSource::len(self.related_source.as_ref());
        let keeping_previous_related =
            !include_rows && related.is_none() && self.anchor.is_some() && cached_related_len > 0;
        let related_count = related.as_ref().map_or(
            if keeping_previous_related {
                cached_related_len
            } else {
                0
            },
            |page| page.rows.len() + 1,
        );
        let related_loading =
            related.is_none() && self.anchor.is_some() && !keeping_previous_related;
        let related_more = related.as_ref().is_some_and(|page| page.next.is_some());
        let related_payload = if include_rows {
            related
        } else {
            None
        };
        let reader_detail = self.loaded_selected.as_ref().or(self.selected.as_ref());
        let (more, previous) = if self.is_date_ascending() {
            (self.query.before.is_some(), self.page.next.is_some())
        } else {
            (self.page.next.is_some(), self.query.before.is_some())
        };
        let mut snapshot = json!({
            "rows":rows,"more":more,"previous":previous,"mailboxes":mailboxes,
            "folder_tree":crate::navigation::folders(&mailboxes),
            "sort":self.query.sort,"ascending":self.query.ascending,"threaded":self.query.threaded,
            "page_count":self.page.rows.len(),
            "checked_count":self.checked.len(),
            "move_operations":archive.move_operations()?,
            "unresolved_operations":archive.unresolved_move_count()? + archive.unresolved_folder_count()? + archive.unresolved_keyword_count()? + archive.unresolved_remote_count()?,
            "selected_moving":self.selected.as_ref().map(|detail|archive.has_pending_move(detail.summary.id)).transpose()?.unwrap_or(false),
            "list_key":list_key,"anchor":self.anchor,
            "selected":self.selected.as_ref().map(|detail| {
                let effective = self.security.view(detail);
                let has_html = effective.as_ref().unwrap_or(detail).html.is_some();
                json!({"summary":detail.summary,"html":has_html})
            }),"related":related_payload,
            "mailbox":self.query.mailbox,"search":self.search,"draft":self.draft,"outbox":outbox.rows,
            "drafts":archive.drafts(self.draft_before.as_ref(),50)?,"draft_count":archive.draft_count()?,
            "attachments":self.attachments,"attachment_message":self.attachment_message,
            "filter":match self.query.filter {ViewFilter::All=>"all",ViewFilter::Unread=>"unread",ViewFilter::Starred=>"starred"},
            "account":Account::load(&self.root)?.map(|account|account.email),"demo":self.demo,
            "busy":self.job.is_some(),"status":self.status,"error":self.error,"html_url":self.html_url,"plain_url":self.plain_url,
            "root":self.root.display().to_string(),
            "font_config":self.font_config.display().to_string(),
            "preferences":self.preferences,
            "font_families":self.font_families,"font_preview_url":self.font_preview_url,
            "discovery":self.discovery,"discovering":self.discovery_job.is_some(),"discovery_error":self.discovery_error,
        });
        snapshot["font_preview_revision"] = json!(self.font_preview_revision);
        snapshot["platform"] = json!(std::env::consts::OS);
        snapshot["web_view"] = json!(crate::reader_backend::WEB_VIEW);
        if !self.calendar_slot.has_provider() {
            self.calendar_slot.with(|cal| {
                snapshot["calendar"] = json!(cal.view);
                snapshot["calendar_writing"] = json!(cal.remote.writing());
                snapshot["calendar_sync_status"] = json!(cal.remote.status(cal.view.as_ref()));
            });
        }
        laps.lap("core");
        snapshot["reader_selected"] = json!(reader_detail.map(|detail| {
            let effective = self.security.view(detail);
            let has_html = effective.as_ref().unwrap_or(detail).html.is_some();
            let summary = match &self.selected {
                Some(live) if live.summary.id == detail.summary.id => &live.summary,
                _ => &detail.summary,
            };
            json!({"summary": summary, "html": has_html})
        }));
        snapshot["action_scope"] = json!(self.action_scope());
        snapshot["related_focus"] = json!(self.related_focus);
        snapshot["recipient_suggestions"] = json!(self.suggestions);
        snapshot["unified_inbox"] = json!(self.query.unified_inbox);
        snapshot["google_oauth_packaged"] = json!(moonmail_network::has_packaged_google_client());
        snapshot["list_version"] = json!(self.list_version);
        snapshot["related_version"] = json!(self.related_version);
        snapshot["related_count"] = json!(related_count);
        snapshot["related_loading"] = json!(related_loading);
        snapshot["related_more"] = json!(related_more);
        snapshot["scroll_to_row"] = json!(self.scroll_to_row);
        snapshot["scroll_seq"] = json!(self.scroll_seq);
        snapshot["inbox_unread"] = json!(self.inbox_unread()?);
        snapshot["scrambled"] = json!(self.scrambled);
        snapshot["account"] = json!(self.query.account);
        snapshot["msgvault_accounts"] =
            json!(archive
            .msgvault_accounts()?
            .into_iter()
            .map(|account| json!({"account":account.account,"importing":account.backfill != 0}))
            .collect::<Vec<_>>());
        // What read-only accounts held back, newest first.
        snapshot["dry_runs"] = json!(archive.dry_runs(200)?);
        snapshot["read_only_build"] = json!(moonmail_network::READ_ONLY_BUILD);
        // Per read-only account: changes that allowing changes sends, and
        // Outbox messages that still wait for an explicit Send.
        let mut held_back = serde_json::Map::new();
        let mut held_messages = serde_json::Map::new();
        let accounts = Account::load_all(&self.root)?;
        for account in &accounts {
            if account.read_only {
                held_back.insert(
                    account.email.clone(),
                    json!(archive.held_back(&account.email)?),
                );
                held_messages.insert(
                    account.email.clone(),
                    json!(archive.held_messages(&account.email)?),
                );
            }
        }
        snapshot["held_back"] = json!(held_back);
        snapshot["held_messages"] = json!(held_messages);
        snapshot["outbox_reader"] = json!(self.outbox_reader);
        snapshot["outbox_previous"] = json!(!self.outbox_history.is_empty());
        snapshot["outbox_show_history"] = json!(self.outbox_show_history);
        let now = chrono::Local::now().fixed_offset();
        if let Some(related_val) = snapshot["related"].as_object_mut() {
            if let Some(anchor) = related_val.get_mut("anchor")
                && let Some(ts) = anchor["date"].as_i64()
                && let Some(fmt) = crate::date_format::format_local(ts, now)
            {
                anchor["date_fmt"] = json!(fmt);
            }
            if let Some(rows) = related_val
                .get_mut("rows")
                .and_then(serde_json::Value::as_array_mut)
            {
                for row in rows {
                    if let Some(ts) = row["date"].as_i64()
                        && let Some(fmt) = crate::date_format::format_local(ts, now)
                    {
                        row["date_fmt"] = json!(fmt);
                    }
                }
            }
        }
        if let Some(rows) = snapshot["outbox"].as_array_mut() {
            for row in rows {
                row["can_verify"] = json!(
                    row["state"] == "sent"
                        && row["rfc_id"].is_string()
                        && accounts.iter().any(|a| row["account"] == a.email
                            && a.transport == moonmail_network::Transport::Imap)
                );
                row["date_label"] = json!(reader::date_label(row["created"].as_i64()));
                if let Some(ts) = row["created"].as_i64()
                    && let Some(fmt) = crate::date_format::format_local(ts, now)
                {
                    row["date_fmt"] = json!(fmt);
                }
            }
        }
        snapshot["outbox_more"] = json!(outbox.next.is_some());
        static KEYMAP_SNAPSHOT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
        snapshot["keymap"] = KEYMAP_SNAPSHOT
            .get_or_init(|| {
                json!(moonmail_core::keymap::snapshot(
                    moonmail_core::keymap::Platform::current()
                ))
            })
            .clone();
        laps.lap("inbox+outbox rows");
        self.outside_snapshot(&mut snapshot, &accounts, &mailboxes)?;
        self.sender_snapshot(&mut snapshot)?;
        self.certificates.snapshot(&mut snapshot);
        laps.lap("outside+sender");
        if let Some(rows) = snapshot["drafts"]["rows"].as_array_mut() {
            for row in rows {
                row["updated_label"] = json!(reader::date_label(
                    row["updated"]
                        .as_i64()
                        .map(|milliseconds| milliseconds / 1000)
                ));
            }
        }
        snapshot["remote_operations"] = json!(archive.remote_operations(None)?);
        let mut deletion_folders = Vec::new();
        for folder in &mailboxes {
            if !self.demo
                && folder.account != "local"
                && let Some(role @ (MailboxRole::Trash | MailboxRole::Junk)) = folder.role
                && archive.role_mailbox(&folder.account, role).ok() == Some(folder.id)
                && (folder.epoch > 0
                    || (accounts.iter().any(|a| {
                        a.email == folder.account
                            && a.transport == moonmail_network::Transport::Jmap
                    }) && archive.is_jmap_folder(folder.id)?)
                    || (accounts.iter().any(|a| {
                        a.email == folder.account
                            && a.transport == moonmail_network::Transport::GmailRest
                    }) && archive.is_gmail_rest_folder(folder.id)?)
                    || (accounts.iter().any(|a| {
                        a.email == folder.account
                            && a.transport == moonmail_network::Transport::Graph
                    }) && archive.is_graph_folder(folder.id)?))
            {
                let (upper, selected_uid) = archive.deletion_bounds(
                    folder.id,
                    folder.epoch,
                    self.selected.as_ref().map(|s| s.summary.id),
                )?;
                deletion_folders.push(json!({"id":folder.id,"name":folder.name,"epoch":folder.epoch,"role":role,"account":folder.account,"upper":upper,"selected_uid":selected_uid}));
            }
        }
        snapshot["deletion_folders"] = json!(deletion_folders);
        snapshot["folder_operations"] = json!(archive.folder_operations()?);
        snapshot["all_keyword_operations"] = json!(archive.all_keyword_operations()?);
        laps.lap("operations");
        let saved_searches = archive.saved_searches()?;
        self.keyword_snapshot(&mut snapshot)?;
        laps.lap("keywords");
        self.mailbox_snapshot(&mut snapshot, &mailboxes, &saved_searches)?;
        laps.lap("mailbox views");
        self.junk_snapshot(&mut snapshot)?;
        self.toolbar_snapshot(&mut snapshot)?;
        self.history_snapshot(&mut snapshot);
        laps.lap("junk+toolbar+history");
        self.rule_snapshot(&mut snapshot)?;
        self.hook_snapshot(&mut snapshot)?;
        laps.lap("rules+hooks");
        self.partition_snapshot(&mut snapshot)?;
        laps.lap("partitions");
        snapshot["columns_key"] = json!(serde_json::to_string(&self.preferences.columns)?);
        snapshot["outbox_pending_count"] = json!(archive.outbox_pending_count()?);
        snapshot["outbox_count"] = json!(archive.outbox_count()?);
        snapshot["syncing"] = json!(self.workers.running());
        snapshot["sync_active"] = json!(self.workers.active());
        snapshot["account_sync_status"] = json!(self.workers.details());
        snapshot["sync_schedule"] = json!(self.workers.label());
        snapshot["write_generation"] = json!(
            self.writer_handle
                .as_ref()
                .map_or(0, ArchiveWriterHandle::generation)
        );
        snapshot["snapshot_seq"] = json!(self.snapshot_seq);
        snapshot["saved_searches"] = json!(saved_searches);
        snapshot["people"] = json!(self.people);
        snapshot["active_saved_search"] = json!(self.active_saved_search);
        laps.lap("counts+searches");
        let move_selection = self.move_selection();
        snapshot["move_account"] = json!(self.move_account(&move_selection)?);
        snapshot["move_selection"] = json!(move_selection);
        laps.lap("move selection");
        snapshot["reader_revision"] = json!(self.reader_revision);
        snapshot["reader_links"] = json!(self.reader_links);
        snapshot["remote_images"] = self
            .image_state
            .notice(&self.reader_links.image_urls, self.demo);
        if !self.reader_links.image_urls.is_empty()
            && self.selected.is_some()
            && self.selected_image_policy()?.0
        {
            snapshot["remote_images"]["can_load"] = json!(false);
            snapshot["remote_images"]["status"] =
                json!("Remote images blocked for junk and deleted mail");
        }
        snapshot["reader_images"] = json!(self.reader_images);
        self.reader_view_snapshot(&mut snapshot);
        laps.lap("reader view");
        snapshot["security"] = self.security.snapshot();
        snapshot["safety"] = self.safety_snapshot();
        snapshot["draft_protection"] = self
            .security
            .draft_snapshot(self.draft.as_ref(), &self.preferences.security);
        snapshot["draft_quote"] = json!(
            self.draft
                .as_ref()
                .filter(|draft| draft.quote_blob.is_some())
                .and_then(|draft| self.security.quote(&draft.id))
        );
        snapshot["thread_warnings"] = json!(
            self.selected
                .as_ref()
                .map(|selected| archive.thread_warnings(selected.summary.id))
                .transpose()?
                .unwrap_or_default()
        );
        laps.lap("security+thread warnings");
        snapshot["received_date"] = json!(reader::date_label(
            reader_detail.and_then(|detail| detail.received_at)
        ));
        snapshot["date_header"] =
            json!(reader_detail.is_some_and(|detail| detail.header_date.is_some()));
        let account = self.identity_settings_account()?;
        snapshot["identities"] = json!(archive.identities(&account)?);
        snapshot["draft_identities"] = json!(
            self.draft
                .as_ref()
                .map(|draft| archive.identities(&draft.account))
                .transpose()?
                .unwrap_or_default()
        );
        snapshot["identity_account"] = json!(account);
        snapshot["identity_new_id"] = json!(self.identity_new_id);
        snapshot["related_sort"] = json!(self.related_sort);
        snapshot["related_ascending"] = json!(self.related_ascending);
        snapshot["related_previous"] = json!(self.related_before.is_some());
        snapshot["related_thread"] = json!(self.relationship == Relationship::Thread);
        snapshot["related_key"] = json!(format!(
            "{:x}-{:x}-{:?}-{}",
            self.anchor.map_or(0, |id| id.0),
            self.related_before.as_ref().map_or(0, |cursor| cursor.id.0),
            self.related_sort,
            u8::from(self.related_ascending)
        ));
        laps.lap("identities");
        Ok(snapshot)
    }

    pub(super) fn listing(&self) -> Result<Vec<serde_json::Value>> {
        let mut rows = Vec::new();
        for summary in &self.page.rows {
            let expanded = self.query.threaded && self.expanded.contains_key(&summary.id);
            let mut row = serde_json::to_value(summary)?;
            row["expanded"] = json!(expanded);
            row["depth"] = json!(0);
            rows.push(row);
            if expanded {
                let query = self.expanded_query(summary.id);
                let children = self.archive()?.page(&query, 100)?;
                if children.next.is_some() || query.before.is_some() {
                    rows.push(json!({"id":summary.id,"thread_pager":true,"thread_more":children.next.is_some(),"thread_cursor":query.before.as_ref().map_or(0, |cursor|cursor.id.0),"depth":1}));
                }
                self.outline_rows(summary.id, &children.rows, &mut rows)?;
            }
        }
        if self
            .preferences
            .columns
            .0
            .iter()
            .any(|c| c.visible && c.field == crate::columns::Field::SpamsieveScore)
        {
            let ids = rows
                .iter()
                .filter_map(|r| r["id"].as_u64().map(MessageId))
                .collect::<Vec<_>>();
            let scores = self.archive()?.spamsieve_scores(&ids)?;
            for row in &mut rows {
                if let Some(score) = row["id"].as_u64().and_then(|id| scores.get(&MessageId(id))) {
                    row["spamsieve_score"] = json!(score.to_string());
                }
            }
        }
        let now = chrono::Local::now().fixed_offset();
        for row in &mut rows {
            row["checked"] = json!(
                !self.related_focus
                    && row["id"]
                        .as_u64()
                        .is_some_and(|id| self.checked.contains(&MessageId(id)))
            );
            if let Some(ts) = row["date"].as_i64()
                && let Some(fmt) = crate::date_format::format_local(ts, now)
            {
                row["date_fmt"] = json!(fmt);
            }
        }
        Ok(rows)
    }

    fn attach_virtual_lists(&self, snapshot: &serde_json::Value) -> Data {
        let mut data = crate::list_source::json_to_data(snapshot);
        if let Data::Map(map) = &mut data {
            map.insert(
                "rows".to_owned(),
                Data::VirtualList(self.list_source.shared()),
            );
            map.insert(
                "related_rows".to_owned(),
                Data::VirtualList(self.related_source.shared()),
            );
        }
        data
    }

    pub(super) fn publish_data(&mut self) -> Result<Data> {
        let mut laps = crate::perf::Laps::new("publish");
        self.refresh_image_policy()?;
        self.snapshot_seq = self.snapshot_seq.wrapping_add(1);
        self.push_sync_slice();
        self.refresh_list_source()?;
        let related = self.related_page()?;
        self.refresh_related_source(related.as_ref());
        let snapshot = self.snapshot_with_related(related, false)?;
        laps.lap("snapshot");
        let data = self.attach_virtual_lists(&snapshot);
        laps.lap("attach_virtual_lists");
        self.cached_snapshot = Some(snapshot);
        Ok(data)
    }

    pub(super) fn publish(&mut self, host: &Handle) -> Result<()> {
        let data = self.publish_data()?;
        host.publish(data);
        Ok(())
    }

    pub(super) fn publish_calendar(&mut self, host: &Handle) -> Result<()> {
        if let Some(snapshot) = &mut self.cached_snapshot {
            if !self.calendar_slot.has_provider() {
                self.calendar_slot.with(|cal| {
                    snapshot["calendar"] = json!(cal.view);
                    snapshot["calendar_writing"] = json!(cal.remote.writing());
                    snapshot["calendar_sync_status"] = json!(cal.remote.status(cal.view.as_ref()));
                });
            }
            snapshot["busy"] = json!(self.job.is_some());
            snapshot["status"] = json!(self.status);
            snapshot["error"] = json!(self.error);
            let snapshot = snapshot.clone();
            host.publish(self.attach_virtual_lists(&snapshot));
            return Ok(());
        }
        self.publish(host)
    }

    pub(super) fn launch(
        &mut self,
        operation: impl FnOnce(PathBuf, mpsc::SyncSender<Event>) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        if self.demo {
            bail!("Demo mode is offline. Launch `just run` to connect an account.");
        }
        if self.job.is_some() {
            bail!("A network operation is already running");
        }
        if self.security.protecting() {
            bail!("Wait for the message being signed or encrypted to finish");
        }
        let (sender, receiver) = mpsc::sync_channel(32);
        let root = self.root.clone();
        std::thread::Builder::new()
            .name("moonmail-network".into())
            .spawn(move || {
                let result = operation(root, sender.clone());
                let _ = sender.send(Event::Done(result.map_err(|error| format!("{error:#}"))));
            })?;
        self.job = Some(receiver);
        self.status = "Working…".into();
        Ok(())
    }

    /// Freeze a draft into the outbox; `send` starts delivery at once.
    pub(super) fn queue_draft(
        &mut self,
        draft: Draft,
        send: bool,
        source: QueueSource,
    ) -> Result<()> {
        if send && self.demo {
            bail!("Sending is disabled in the synthetic demo");
        }
        if send && (self.job.is_some() || self.security.protecting()) {
            bail!("Wait for the current network operation to finish");
        }
        let account = if self.demo && draft.account == "you@example.com" {
            Account::fastmail("you@example.com")?
        } else {
            Account::load_for(&self.root, &draft.account)?
                .context("Reconnect this draft's sending account or choose another From account")?
        };
        // A redirect resends the original unchanged, so it is never signed
        // or encrypted again.
        if draft.redirect.is_some() {
            let (raw, recipients) = self.prepare_redirect(&account, &draft)?;
            return self.finish_queue(draft, &account.email, &raw, &recipients, send, source);
        }
        self.protect_and_queue(draft, account, send, source)
    }

    /// Store the frozen bytes and queue them; `send` starts delivery at once.
    pub(super) fn finish_queue(
        &mut self,
        draft: Draft,
        account: &str,
        raw: &[u8],
        recipients: &[String],
        send: bool,
        source: QueueSource,
    ) -> Result<()> {
        let blob = FileBlobs::new(&self.root).put(raw)?;
        // A redirect keeps the original's Message-ID, which already names a
        // message in the archive: its sent copy is not tracked by that ID.
        let message_id = if draft.redirect.is_some() {
            None
        } else {
            moonmail_core::MimeParser::parse(&moonmail_mime::StalwartParser::default(), raw)?
                .message_id
        };
        let draft_for_queue = draft.clone();
        let account_owned = account.to_owned();
        let recipients_owned = recipients.to_vec();
        let id = self.write_high("queue_outbox", move |archive| match source {
            QueueSource::SavedDraft { approval } => archive.queue_saved_draft(
                &draft_for_queue,
                &account_owned,
                &blob,
                &recipients_owned,
                message_id.as_deref(),
                approval,
            ),
            QueueSource::CalendarReply => archive.queue_with_message_id(
                &draft_for_queue,
                &account_owned,
                &blob,
                &recipients_owned,
                message_id.as_deref(),
            ),
        })?;
        if self.draft.as_ref().is_some_and(|open| open.id == draft.id) {
            self.draft = None;
        }
        self.outbox_before = None;
        self.outbox_history.clear();
        if send {
            let writer = self.writer_handle()?;
            self.launch(move |root, _| {
                Ok(moonmail_network::send_queued_with_writer(
                    &root, id, writer,
                )?)
            })?;
        } else {
            self.status = "Queued locally. Open Outbox to send, edit, or cancel.".into();
        }
        Ok(())
    }
}
