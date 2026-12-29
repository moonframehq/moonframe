//! What the window shows, as data for its mods. [`Mail::snapshot_with_related`]
//! gathers it, a part of the window at a time.

use crate::provider::*;

impl Mail {
    #[cfg(any(test, feature = "capture"))]
    pub(super) fn snapshot(&self) -> Result<serde_json::Value> {
        self.snapshot_with_related(self.related_page()?, true)
    }

    pub(super) fn snapshot_with_related(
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
        let mut snapshot = self.page_snapshot(related, include_rows, &mailboxes, &outbox)?;
        calendar_snapshot(&self.calendar_slot, &mut snapshot);
        laps.lap("core");
        self.list_snapshot(&mut snapshot)?;
        let accounts = Account::load_all(&self.root)?;
        self.held_back_snapshot(&mut snapshot, &accounts)?;
        self.outbox_snapshot(&mut snapshot, &outbox);
        let now = chrono::Local::now().fixed_offset();
        date_related(&mut snapshot["related"], now);
        date_outbox(&mut snapshot["outbox"], &accounts, now);
        snapshot["keymap"] = keymap();
        laps.lap("inbox+outbox rows");
        self.outside_snapshot(&mut snapshot, &accounts, &mailboxes)?;
        self.sender_snapshot(&mut snapshot)?;
        self.certificates.snapshot(&mut snapshot);
        laps.lap("outside+sender");
        date_drafts(&mut snapshot["drafts"]);
        snapshot["remote_operations"] = json!(archive.remote_operations(None)?);
        snapshot["deletion_folders"] = json!(self.deletion_folders(&mailboxes, &accounts)?);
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
        self.counts_snapshot(&mut snapshot, &saved_searches)?;
        laps.lap("counts+searches");
        let move_selection = self.move_selection();
        snapshot["move_account"] = json!(self.move_account(&move_selection)?);
        snapshot["move_selection"] = json!(move_selection);
        laps.lap("move selection");
        self.images_snapshot(&mut snapshot)?;
        self.reader_view_snapshot(&mut snapshot);
        laps.lap("reader view");
        self.protection_snapshot(&mut snapshot)?;
        laps.lap("security+thread warnings");
        self.identity_snapshot(&mut snapshot)?;
        self.related_snapshot(&mut snapshot);
        snapshot["meeting_brief"] = self.meeting_brief.snapshot(now);
        self.reply_zero.write_snapshot(&mut snapshot);
        snapshot["subscriptions"] = self.subscriptions.snapshot(self.demo);
        laps.lap("identities");
        Ok(snapshot)
    }

    /// The message the reader shows: the open one, else the last loaded.
    fn reader_detail(&self) -> Option<&MailDetail> {
        self.loaded_selected.as_ref().or(self.selected.as_ref())
    }

    /// The page of messages, what is open, and how the app is doing.
    fn page_snapshot(
        &self,
        related: Option<moonmail_core::RelatedPage>,
        include_rows: bool,
        mailboxes: &[moonmail_core::Mailbox],
        outbox: &moonmail_store::OutboxPage,
    ) -> Result<serde_json::Value> {
        let archive = self.archive()?;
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
        let related_payload = if include_rows { related } else { None };
        let (more, previous) = if self.is_date_ascending() {
            (self.query.before.is_some(), self.page.next.is_some())
        } else {
            (self.page.next.is_some(), self.query.before.is_some())
        };
        let mut snapshot = json!({
            "rows":rows,"more":more,"previous":previous,"mailboxes":mailboxes,
            "folder_tree":crate::navigation::folders(mailboxes),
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
        snapshot["related_count"] = json!(related_count);
        snapshot["related_loading"] = json!(related_loading);
        snapshot["related_more"] = json!(related_more);
        Ok(snapshot)
    }

    fn list_snapshot(&self, snapshot: &mut serde_json::Value) -> Result<()> {
        let archive = self.archive()?;
        let reader_detail = self.reader_detail();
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
        Ok(())
    }

    fn held_back_snapshot(
        &self,
        snapshot: &mut serde_json::Value,
        accounts: &[Account],
    ) -> Result<()> {
        let archive = self.archive()?;
        // What read-only accounts held back, newest first.
        snapshot["dry_runs"] = json!(archive.dry_runs(200)?);
        snapshot["read_only_build"] = json!(moonmail_network::READ_ONLY_BUILD);
        // Per read-only account: changes that allowing changes sends, and
        // Outbox messages that still wait for an explicit Send.
        let mut held_back = serde_json::Map::new();
        let mut held_messages = serde_json::Map::new();
        for account in accounts.iter().filter(|account| account.read_only) {
            held_back.insert(
                account.email.clone(),
                json!(archive.held_back(&account.email)?),
            );
            held_messages.insert(
                account.email.clone(),
                json!(archive.held_messages(&account.email)?),
            );
        }
        snapshot["held_back"] = json!(held_back);
        snapshot["held_messages"] = json!(held_messages);
        Ok(())
    }

    fn outbox_snapshot(
        &self,
        snapshot: &mut serde_json::Value,
        outbox: &moonmail_store::OutboxPage,
    ) {
        snapshot["outbox_reader"] = json!(self.outbox_reader);
        snapshot["outbox_previous"] = json!(!self.outbox_history.is_empty());
        snapshot["outbox_show_history"] = json!(self.outbox_show_history);
        snapshot["outbox_more"] = json!(outbox.next.is_some());
    }

    /// The Trash and Junk folders that can be emptied, with how much of
    /// each a request to empty it now covers.
    fn deletion_folders(
        &self,
        mailboxes: &[moonmail_core::Mailbox],
        accounts: &[Account],
    ) -> Result<Vec<serde_json::Value>> {
        let archive = self.archive()?;
        let mut deletion_folders = Vec::new();
        for folder in mailboxes {
            let Some(role @ (MailboxRole::Trash | MailboxRole::Junk)) = folder.role else {
                continue;
            };
            if self.demo
                || folder.account == "local"
                || archive.role_mailbox(&folder.account, role).ok() != Some(folder.id)
                || !self.has_synced(folder, accounts)?
            {
                continue;
            }
            let (upper, selected_uid) = archive.deletion_bounds(
                folder.id,
                folder.epoch,
                self.selected.as_ref().map(|s| s.summary.id),
            )?;
            deletion_folders.push(json!({"id":folder.id,"name":folder.name,"epoch":folder.epoch,"role":role,"account":folder.account,"upper":upper,"selected_uid":selected_uid}));
        }
        Ok(deletion_folders)
    }

    /// Whether `folder` is one its account's server knows.
    fn has_synced(&self, folder: &moonmail_core::Mailbox, accounts: &[Account]) -> Result<bool> {
        if folder.epoch > 0 {
            return Ok(true);
        }
        let archive = self.archive()?;
        let uses = |transport| {
            accounts
                .iter()
                .any(|a| a.email == folder.account && a.transport == transport)
        };
        Ok(
            (uses(moonmail_network::Transport::Jmap) && archive.is_jmap_folder(folder.id)?)
                || (uses(moonmail_network::Transport::GmailRest)
                    && archive.is_gmail_rest_folder(folder.id)?)
                || (uses(moonmail_network::Transport::Graph)
                    && archive.is_graph_folder(folder.id)?),
        )
    }

    fn counts_snapshot(
        &self,
        snapshot: &mut serde_json::Value,
        saved_searches: &[moonmail_store::SavedSearch],
    ) -> Result<()> {
        let archive = self.archive()?;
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
        Ok(())
    }

    fn images_snapshot(&self, snapshot: &mut serde_json::Value) -> Result<()> {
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
        Ok(())
    }

    fn protection_snapshot(&self, snapshot: &mut serde_json::Value) -> Result<()> {
        let archive = self.archive()?;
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
        Ok(())
    }

    fn identity_snapshot(&self, snapshot: &mut serde_json::Value) -> Result<()> {
        let archive = self.archive()?;
        let reader_detail = self.reader_detail();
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
        Ok(())
    }

    fn related_snapshot(&self, snapshot: &mut serde_json::Value) {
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
    }
}

/// What the calendar shows, unless a provider of its own publishes it.
pub(super) fn calendar_snapshot(slot: &CalendarSlot, snapshot: &mut serde_json::Value) {
    if slot.has_provider() {
        return;
    }
    slot.with(|cal| {
        snapshot["calendar"] = json!(cal.view);
        snapshot["calendar_writing"] = json!(cal.remote.writing());
        snapshot["calendar_sync_status"] = json!(cal.remote.status(cal.view.as_ref()));
    });
}

type Now = chrono::DateTime<chrono::FixedOffset>;

/// Writes `row`'s time in `key` as a person reads it.
fn date(row: &mut serde_json::Value, key: &str, now: Now) {
    if let Some(ts) = row[key].as_i64()
        && let Some(fmt) = crate::date_format::format_local(ts, now)
    {
        row["date_fmt"] = json!(fmt);
    }
}

fn date_related(related: &mut serde_json::Value, now: Now) {
    let Some(related) = related.as_object_mut() else {
        return;
    };
    if let Some(anchor) = related.get_mut("anchor") {
        date(anchor, "date", now);
    }
    let rows = related
        .get_mut("rows")
        .and_then(serde_json::Value::as_array_mut);
    for row in rows.into_iter().flatten() {
        date(row, "date", now);
    }
}

fn date_outbox(outbox: &mut serde_json::Value, accounts: &[Account], now: Now) {
    for row in outbox.as_array_mut().into_iter().flatten() {
        row["can_verify"] = json!(
            row["state"] == "sent"
                && row["rfc_id"].is_string()
                && accounts.iter().any(|a| row["account"] == a.email
                    && a.transport == moonmail_network::Transport::Imap)
        );
        row["date_label"] = json!(reader::date_label(row["created"].as_i64()));
        date(row, "created", now);
    }
}

fn date_drafts(drafts: &mut serde_json::Value) {
    for row in drafts["rows"].as_array_mut().into_iter().flatten() {
        row["updated_label"] = json!(reader::date_label(
            row["updated"]
                .as_i64()
                .map(|milliseconds| milliseconds / 1000)
        ));
    }
}

fn keymap() -> serde_json::Value {
    static KEYMAP_SNAPSHOT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    KEYMAP_SNAPSHOT
        .get_or_init(|| {
            json!(moonmail_core::keymap::snapshot(
                moonmail_core::keymap::Platform::current()
            ))
        })
        .clone()
}
