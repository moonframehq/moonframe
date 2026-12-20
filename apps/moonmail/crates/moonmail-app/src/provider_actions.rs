use crate::provider::*;

impl Mail {
    pub(super) fn handle(&mut self, message: Data) -> Result<()> {
        let text = |key| {
            message
                .get(key)
                .and_then(Data::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let action = text("action");
        if matches!(
            action.as_str(),
            "draft"
                | "draft_close"
                | "draft_detach"
                | "draft_attach"
                | "draft_identity"
                | "draft_account"
                | "draft_signature"
                | "draft_markdown"
                | "draft_protection"
                | "queue"
                | "queue_only"
        ) {
            let id = text("id");
            if self.draft.as_ref().is_none_or(|draft| draft.id != id)
                && self
                    .composers
                    .as_ref()
                    .is_some_and(|windows| windows.contains(&id))
            {
                self.draft = self.archive()?.draft(&id)?;
            }
        }
        let had_checked = !self.checked.is_empty();
        if matches!(
            action.as_str(),
            "folder"
                | "account"
                | "inbox"
                | "filter"
                | "next"
                | "previous"
                | "first"
                | "sort"
                | "threaded"
                | "expand"
        ) {
            self.clear_checked();
            self.related_focus = false;
        }
        match action.as_str() {
            "calendar_open" | "calendar_attach" | "calendar_folder" | "calendar_load"
            | "calendar_connect" | "calendar_invite" | "calendar_accept" => {
                self.handle_calendar(&action, &message)?;
            },
            "calendar_jump" => {
                self.calendar_jump(&message)?;
            },
            "calendar_mail_accept" => self.accept_mail_invite(&message)?,
            "toggle_scramble" => self.scrambled = !self.scrambled,
            "dry_run_clear" => {
                self.write_high("clear_dry_runs", |archive| archive.clear_dry_runs())?;
                self.status = "Dry-run log cleared".into();
            },
            "partition_close" => {
                self.partition_panel = false;
                self.calendar_slot.with(|cal| cal.active = false);
                if std::mem::take(&mut self.deferred_mail_refresh) {
                    self.refresh()?;
                }
            },
            "people" => self.people = self.archive()?.frequent_correspondents(30)?,
            "partition_open" | "partition_field" | "partition_first" | "partition_next"
            | "partition_choose" => self.handle_partition(&action, &message)?,
            "agent_request" => self.handle_agent_request(&message)?,
            "agent_access_toggle"
            | "agent_key_create"
            | "agent_key_rotate"
            | "agent_key_revoke"
            | "agent_key_delete"
            | "agent_key_dismiss"
            | "agent_perm_toggle"
            | "agent_preset_apply"
            | "agent_undo" => self.handle_agent_settings(&action, &message)?,
            "rule_preview" | "rule_save" | "rule_delete" | "rule_apply" | "rule_first"
            | "rule_next" => self.handle_rule(&action, &message)?,
            "hook_open" | "hook_preview" | "hook_save" | "hook_delete" | "hook_test"
            | "hook_pause" | "hook_retry" => self.handle_hook(&action, &message)?,
            "gmail_label_set" | "keyword_set" | "keyword_label" | "keyword_account"
            | "keyword_next" | "keyword_first" | "keyword_retry" | "keyword_discard" => {
                self.handle_keyword(&action, &message)?
            },
            "mark_mailbox_read"
            | "confirm_empty_mailbox"
            | "mailing_lists"
            | "mailbox_style"
            | "unread_badges" => self.handle_mailbox(&action, &message)?,
            "spamsieve_evaluate" | "spamsieve_rescore" => {
                anyhow::ensure!(cfg!(target_os = "macos"), "SpamSieve requires macOS");
                let ids = self.move_selection();
                let source = self.query.mailbox;
                let score_only = action == "spamsieve_rescore";
                self.write_high("spamsieve_evaluate", move |a| {
                    a.evaluate_spamsieve(&ids, source, score_only)
                })?;
                self.status = "Queued for SpamSieve".into();
            },
            "spamsieve_settings" => self.configure_spamsieve(&message)?,
            "junk_report_folder" | "junk_messages" | "not_junk_messages" | "mute_thread"
            | "unmute_thread" | "mute_archive" => self.handle_junk(&action, &message)?,
            "history_back" | "history_forward" => return self.go_history(action == "history_back"),
            "toolbar_edit" => self.edit_toolbar(&message)?,
            "confirm_empty_folder" | "confirm_delete_message" => {
                self.confirm_expunge(&action, &message)?
            },
            "retry_draft_upload" => {
                anyhow::ensure!(
                    self.job.is_none(),
                    "Wait for the current Sync before retrying"
                );
                let message_id = text("message_id");
                self.write_high("retry_draft_upload", move |archive| {
                    archive.retry_draft_upload(&message_id)
                })?;
            },
            "expunge_dismiss" => {
                let id = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .context("Missing operation")?;
                self.write_high("expunge_dismiss", move |archive| {
                    archive.finish_expunge(id, "dismissed")
                })?;
            },
            "expunge_retry" => {
                let id = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .context("Missing operation")?;
                self.write_high("expunge_retry", move |archive| {
                    archive.finish_expunge(id, "queued")
                })?;
            },
            "folder_create" | "folder_rename" | "folder_delete" | "folder_cancel"
            | "folder_dismiss" => self.handle_folder_edit(&action, &message)?,
            "seek_unread" | "seek_thread" => {
                self.seek_message(text("value") == "up", action == "seek_unread")?;
            },
            "thread_read" | "thread_unread" => {
                let id = self
                    .selected
                    .as_ref()
                    .context("Select a message first")?
                    .summary
                    .id;
                if let Some(expected) = message.get("id").and_then(Data::as_i64) {
                    anyhow::ensure!(expected == id.0 as i64, "Thread selection changed");
                }
                let seen = action == "thread_read";
                let count = self.write_high("set_thread_seen", move |archive| {
                    archive.set_thread_seen(id, seen)
                })?;
                self.flush_messages(&[id])?;
                let updated = self.archive()?.live_summary(id)?;
                if let (Some(detail), Some(summary)) = (&mut self.selected, updated)
                    && detail.summary.id == id
                {
                    detail.summary = summary;
                }
                self.refresh()?;
                self.status = format!(
                    "{count} thread messages marked {} across all folders",
                    if seen { "read" } else { "unread" }
                );
            },
            "selection_flag" => {
                let ids = self.move_selection();
                self.validate_move_choice(&message, &ids)?;
                let value = message
                    .get("value")
                    .and_then(Data::as_bool)
                    .context("Choose a flag value")?;
                let kind = text("kind");
                let ids_for_write = ids.clone();
                let count = self.write_high("selection_flag", move |archive| {
                    archive.set_flags(&ids_for_write, &kind, value)
                })?;
                self.flush_messages(&ids)?;
                self.refresh()?;
                // Refresh displayed flags without turning an explicit unread
                // command back into a read through reader-selection side effects.
                if let Some(selected_id) = self.selected.as_ref().map(|d| d.summary.id) {
                    let updated = self.archive()?.live_summary(selected_id)?;
                    if let (Some(detail), Some(summary)) = (&mut self.selected, updated) {
                        detail.summary = summary;
                    }
                }
                self.status = format!("Updated {count} selected message(s)");
            },
            "toggle_selection" => {
                let id = MessageId(
                    message
                        .get("id")
                        .and_then(Data::as_i64)
                        .filter(|id| *id > 0)
                        .context("Choose a visible message")? as u64,
                );
                if !self.is_visible_message(id)? {
                    bail!("Choose a visible message");
                }
                if self.related_focus {
                    self.checked.clear();
                    self.related_focus = false;
                }
                if !self.checked.remove(&id) {
                    if self.checked.len() >= 100 {
                        bail!("Select at most 100 messages at a time");
                    }
                    self.checked.insert(id);
                    self.selection_anchor = Some(id);
                }
                self.mark_selection_dirty();
            },
            "clear_selection" => {
                self.clear_checked();
                self.status.clear();
            },
            "archive_messages" | "trash_messages" | "move_messages" | "choose_move"
            | "choose_copy" | "copy_messages" => {
                let ids = self.move_selection();
                anyhow::ensure!(!ids.is_empty(), "Select a message first");
                if action == "choose_move" || action == "choose_copy" {
                    self.validate_move_choice(&message, &ids)?;
                }
                let target = match action.as_str() {
                    "archive_messages" => moonmail_store::MoveTarget::Role(MailboxRole::Archive),
                    "trash_messages" => moonmail_store::MoveTarget::Role(MailboxRole::Trash),
                    _ => moonmail_store::MoveTarget::Folder(
                        message
                            .get("id")
                            .and_then(Data::as_i64)
                            .context("Choose a destination folder")?,
                    ),
                };
                // Correspondence spans folders: each message files from its
                // own single source folder, not the main list's.
                let (source, unified_inbox) = if self.related_focus {
                    (None, false)
                } else {
                    (self.query.mailbox, self.query.unified_inbox)
                };
                let copying = action == "choose_copy" || action == "copy_messages";
                let outcome =
                    self.queue_transfers_in_batches(&ids, source, target, copying, unified_inbox)?;
                self.flush_messages(&ids)?;
                self.clear_checked();
                self.related_dirty = true;
                self.refresh()?;
                self.status = format!(
                    "{} message(s): local {} applied; remote operations queued",
                    outcome.queued,
                    if copying { "copies" } else { "moves" }
                );
                if outcome.skipped > 0 {
                    let reason = outcome
                        .first_error
                        .map(|error| format!(": {error}"))
                        .unwrap_or_default();
                    self.status
                        .push_str(&format!("; {} skipped{reason}", outcome.skipped));
                }
            },
            "select_all" => self.select_all()?,
            "folder_sync" => {
                let id = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .context("Choose a folder")?;
                let enabled = message
                    .get("enabled")
                    .and_then(Data::as_bool)
                    .context("Choose sync preference")?;
                let account = text("account");
                anyhow::ensure!(
                    Account::load_for(&self.root, &account)?
                        .is_some_and(|a| a.transport == moonmail_network::Transport::Imap)
                        && self
                            .archive()?
                            .mailboxes()?
                            .iter()
                            .any(|folder| folder.id == id && folder.account == account),
                    "Choose a folder on a connected IMAP account"
                );
                self.write_high("folder_sync", move |archive| {
                    archive.set_sync_enabled(id, enabled)
                })?;
                self.workers.flush(&account);
                self.refresh()?;
            },
            "folder_role" => {
                let id = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .context("Choose a folder")?;
                let role = match text("role").as_str() {
                    "archive" => Some(MailboxRole::Archive),
                    "trash" => Some(MailboxRole::Trash),
                    "sent" => Some(MailboxRole::Sent),
                    "junk" => Some(MailboxRole::Junk),
                    "drafts" => Some(MailboxRole::Drafts),
                    "default" => None,
                    _ => bail!("Choose Archive, Trash, Sent, Junk, or server default"),
                };
                self.write_high("folder_role", move |archive| {
                    archive.set_mailbox_role(id, role)
                })?;
                self.status = "Folder role saved".into();
            },
            "cancel_move" | "dismiss_move" => {
                let id = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .context("Choose a mail operation")?;
                let cancel = action == "cancel_move";
                self.write_high("move_operation_update", move |archive| {
                    if cancel {
                        archive.cancel_move(id)
                    } else {
                        archive.dismiss_unknown_move(id)
                    }
                })?;
                self.status = "Mail operation updated".into();
            },
            "undo_move" => {
                let id = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .context("Choose a mail operation")?;
                let folder =
                    self.write_high("move_operation_undo", move |archive| archive.undo_move(id))?;
                self.related_dirty = true;
                self.refresh()?;
                self.status = format!("Undone: the message goes back to {folder}");
            },
            "fonts_load" => {
                if self.font_families.is_empty() {
                    self.font_families = crate::fonts::installed();
                }
            },
            "font_preview" => {
                let font = crate::fonts::ReaderFont {
                    family: text("family"),
                    size: text("size").parse().context("Enter a font size")?,
                };
                let html = crate::fonts::preview(&font)?;
                self.font_preview_revision = self.font_preview_revision.wrapping_add(1);
                let path = self
                    .reader_dir
                    .as_ref()
                    .context("Preview directory is missing")?
                    .path()
                    .join(format!("font-{}.html", self.font_preview_revision % 2));
                std::fs::write(&path, html)?;
                self.font_preview_url = format!(
                    "{}?revision={}",
                    url::Url::from_file_path(path)
                        .map_err(|_| anyhow::anyhow!("Invalid preview path"))?,
                    self.font_preview_revision
                );
            },
            "account_discover" => {
                anyhow::ensure!(
                    self.discovery_job.is_none(),
                    "Account discovery is already running"
                );
                let email = text("email").trim().to_owned();
                moonmail_network::validate_address(&email)?;
                self.discovery = None;
                self.discovery_error.clear();
                let (sender, receiver) = mpsc::sync_channel(1);
                let lookup_mx = !self.demo;
                std::thread::Builder::new()
                    .name("moonmail-discovery".into())
                    .spawn(move || {
                        let _ = sender.send(
                            crate::account_setup::discover(&email, lookup_mx)
                                .map_err(|error| format!("{error:#}")),
                        );
                    })?;
                self.discovery_job = Some(receiver);
            },
            "folder" | "account" | "inbox" => {
                let mailbox = (action == "folder")
                    .then(|| message.get("id").and_then(Data::as_i64))
                    .flatten()
                    .filter(|id| *id > 0);
                let account = (action == "account").then(|| text("account"));
                let mut focused_folder = None;
                if let Some(id) = mailbox {
                    let folder = self
                        .archive()?
                        .mailboxes()?
                        .into_iter()
                        .find(|folder| folder.id == id && folder.selectable)
                        .context("This folder is no longer available")?;
                    if folder.sync_enabled {
                        focused_folder = Some((folder.account, folder.name));
                    }
                }
                if let Some(account) = &account {
                    anyhow::ensure!(
                        self.archive()?
                            .mailboxes()?
                            .iter()
                            .any(|folder| &folder.account == account),
                        "This account is no longer available"
                    );
                }
                self.query.unified_inbox = action == "inbox";
                self.query.mailbox = mailbox;
                self.query.account = account;
                self.query.filter = ViewFilter::All;
                if let Some((account, name)) = focused_folder {
                    self.workers.focus(&account, &name);
                } else {
                    self.workers.clear_focus();
                }
                self.set_search(String::new(), None, false)?;
                self.scroll_to_edge();
                if self.selected.as_ref().is_some_and(|detail| {
                    !self.page.rows.iter().any(|row| row.id == detail.summary.id)
                }) {
                    self.clear_reader();
                }
                if self
                    .anchor
                    .is_some_and(|id| !self.page.rows.iter().any(|row| row.id == id))
                {
                    self.anchor = None;
                    self.related_before = None;
                }
            },
            "filter" => {
                self.collapsed_branches.clear();
                self.expanded.clear();
                self.query.before = None;
                self.query.filter = match text("value").as_str() {
                    "unread" => ViewFilter::Unread,
                    "starred" => ViewFilter::Starred,
                    _ => ViewFilter::All,
                };
                self.refresh()?;
                self.scroll_to_edge();
                self.retarget_reader();
            },
            "search" => {
                // A search from a view with no mail list (Outbox, Drafts,
                // People…) searches All Messages; see docs/guide.md.
                self.set_search(text("value"), None, text("scope") == "all")?;
                self.scroll_to_edge();
            },
            "search_save" | "search_open" | "search_delete" => {
                self.handle_search(&action, &message)?;
                self.refresh_smart_counts(true)?;
            },
            "next" => {
                self.next_page()?;
            },
            "previous" => {
                self.previous_page()?;
            },
            "first" => {
                self.collapsed_branches.clear();
                self.expanded.clear();
                self.query.before = None;
                self.refresh()?;
                self.scroll_to_edge();
            },
            "sort" => {
                let sort = match text("field").as_str() {
                    "sender" => SortField::Sender,
                    "subject" => SortField::Subject,
                    _ => SortField::Date,
                };
                let same_field = sort == self.query.sort;
                let full_in_memory = self.page.next.is_none() && self.query.before.is_none();
                self.query.ascending = if same_field {
                    !self.query.ascending
                } else {
                    sort != SortField::Date
                };
                self.query.sort = sort;
                self.query.before = None;
                self.preferences.sort = self.query.sort;
                self.preferences.sort_ascending = self.query.ascending;
                let _ = self.preferences.save(&self.root);
                if full_in_memory && same_field {
                    self.page.rows.reverse();
                    std::mem::swap(&mut self.page.first, &mut self.page.last);
                    self.list_dirty = true;
                    self.list_reverse_only = !self.query.threaded && !had_checked;
                } else if full_in_memory && !self.query.threaded {
                    let ascending = self.query.ascending;
                    self.page.rows.sort_by(|a, b| {
                        let base = match sort {
                            SortField::Date => a.date.cmp(&b.date),
                            SortField::Sender => cmp_nocase(&a.sender, &b.sender),
                            SortField::Subject => cmp_nocase(&a.subject, &b.subject),
                        }
                        .then_with(|| a.id.cmp(&b.id));
                        if ascending { base } else { base.reverse() }
                    });
                    let cursor_for = |row: &moonmail_core::MailSummary| PageCursor {
                        date: row.date,
                        id: row.id,
                        text: match sort {
                            SortField::Date => String::new(),
                            SortField::Sender => row.sender.clone(),
                            SortField::Subject => row.subject.clone(),
                        },
                    };
                    self.page.first = self.page.rows.first().map(cursor_for);
                    self.page.last = self.page.rows.last().map(cursor_for);
                    self.mark_list_dirty();
                } else {
                    self.refresh()?;
                }
                self.scroll_to_edge();
            },
            "threaded" => {
                self.query.threaded = !self.query.threaded;
                self.preferences.threaded = self.query.threaded;
                self.preferences.save(&self.root)?;
                self.query.before = None;
                self.collapsed_branches.clear();
                self.expanded.clear();
                self.refresh()?;
                self.scroll_to_edge();
            },
            "expand" => {
                if let Some(id) = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .filter(|id| *id > 0)
                {
                    let id = MessageId(id as u64);
                    if self
                        .page
                        .rows
                        .iter()
                        .any(|row| row.id == id && row.thread_count > 1)
                        && self.expanded.remove(&id).is_none()
                    {
                        self.ensure_prepared_search()?;
                        self.expanded.insert(id, None);
                    }
                    self.mark_list_dirty();
                }
            },
            "thread_branch" => {
                let group = MessageId(
                    message
                        .get("group")
                        .and_then(Data::as_i64)
                        .context("Missing thread")? as u64,
                );
                let id = MessageId(
                    message
                        .get("id")
                        .and_then(Data::as_i64)
                        .context("Missing branch")? as u64,
                );
                anyhow::ensure!(
                    self.has_visible_branch(group, id)?,
                    "This thread branch is no longer visible"
                );
                if !self.collapsed_branches.remove(&(group, id)) {
                    self.collapsed_branches.insert((group, id));
                }
                self.clear_checked();
                self.mark_list_dirty();
            },
            "thread_first" | "thread_next" => {
                self.handle_thread_page(&action, &message)?;
                self.mark_list_dirty();
            },
            "columns_edit" => {
                anyhow::ensure!(
                    text("base") == serde_json::to_string(&self.preferences.columns)?,
                    "Column layout changed; use the refreshed controls"
                );
                let prev_spam = self
                    .preferences
                    .columns
                    .0
                    .iter()
                    .any(|c| c.visible && c.field == crate::columns::Field::SpamsieveScore);
                let mut settings = self.preferences.clone();
                settings.columns = settings.columns.edit(
                    &text("operation"),
                    &text("field"),
                    message.get("width").and_then(Data::as_i64),
                )?;
                settings.save(&self.root)?;
                let next_spam = settings
                    .columns
                    .0
                    .iter()
                    .any(|c| c.visible && c.field == crate::columns::Field::SpamsieveScore);
                self.preferences = settings;
                if prev_spam != next_spam {
                    self.mark_list_dirty();
                }
                self.status = "Column layout saved".into();
            },
            "folder_spacing" => {
                let step = match message.get("step").and_then(Data::as_i64) {
                    Some(-2) => -2,
                    Some(2) => 2,
                    _ => anyhow::bail!("Invalid folder spacing step"),
                };
                let mut settings = self.preferences.clone();
                settings.folder_row_height = settings
                    .folder_row_height
                    .saturating_add_signed(step)
                    .clamp(20, 32);
                settings.save(&self.root)?;
                self.preferences = settings;
            },
            "list_position" => {
                let mut settings = self.preferences.clone();
                let value = text("value");
                let position = if value == "toggle" {
                    settings.list_position.toggle(settings.layout)
                } else {
                    crate::layout::ListPosition::parse(&value)?
                };
                settings.list_position = position;
                settings.save(&self.root)?;
                self.status = position.status_label(settings.layout);
                self.preferences = settings;
            },
            "layout" => {
                let layout = crate::layout::Layout::parse(&text("value"))?;
                let zen_changed = (self.preferences.layout == crate::layout::Layout::Zen)
                    != (layout == crate::layout::Layout::Zen);
                let mut settings = self.preferences.clone();
                settings.layout = layout;
                settings.save(&self.root)?;
                self.preferences = settings;
                if zen_changed {
                    self.mark_list_dirty();
                }
                self.status = format!("{} layout", layout.label());
            },
            "settings_save" => {
                let settings = crate::fonts::Preferences {
                    security: crate::security_settings::SecuritySettings {
                        verified_rendering: message
                            .get("verified_rendering")
                            .and_then(Data::as_bool)
                            .unwrap_or(self.preferences.security.verified_rendering),
                        lookup_keys: message
                            .get("lookup_keys")
                            .and_then(Data::as_bool)
                            .unwrap_or(self.preferences.security.lookup_keys),
                        collect_certificates: message
                            .get("collect_certificates")
                            .and_then(Data::as_bool)
                            .unwrap_or(self.preferences.security.collect_certificates),
                        ..self.preferences.security.clone()
                    },
                    interface_family: text("interface_family").trim().to_owned(),
                    list_family: text("list_family").trim().to_owned(),
                    folder_row_height: match message.get("folder_row_height") {
                        Some(height) => height
                            .as_i64()
                            .and_then(|n| u16::try_from(n).ok())
                            .context("Invalid folder row height")?,
                        None => self.preferences.folder_row_height,
                    },
                    font_size: text("font_size")
                        .parse()
                        .context("Enter an interface font size between 10 and 16")?,
                    reader: crate::fonts::ReaderFont {
                        family: text("reader_family").trim().to_owned(),
                        size: text("reader_size")
                            .parse()
                            .context("Enter a reader font size between 8 and 32")?,
                    },
                    reader_renderer: match text("reader_renderer").as_str() {
                        "" => self.preferences.reader_renderer,
                        name => serde_json::from_value(json!(name))
                            .context("Unknown reader renderer")?,
                    },
                    trusted_remote_images: message
                        .get("trusted_remote_images")
                        .and_then(Data::as_bool)
                        .unwrap_or(self.preferences.trusted_remote_images),
                    load_remote_images: message
                        .get("load_remote_images")
                        .and_then(Data::as_bool)
                        .unwrap_or(self.preferences.load_remote_images),
                    threaded: message
                        .get("threaded")
                        .and_then(Data::as_bool)
                        .unwrap_or(false),
                    sort: self.preferences.sort,
                    sort_ascending: self.preferences.sort_ascending,
                    related_ascending: self.preferences.related_ascending,
                    mark_read: message
                        .get("mark_read")
                        .and_then(Data::as_bool)
                        .unwrap_or(true),
                    sync_paused: self.preferences.sync_paused,
                    sync_minutes: if text("sync_minutes").is_empty() {
                        self.preferences.sync_minutes
                    } else {
                        text("sync_minutes")
                            .parse()
                            .context("Invalid sync interval")?
                    },
                    // A client that does not know about icons keeps the saved one.
                    app_icon: match text("app_icon").as_str() {
                        "" => self.preferences.app_icon,
                        name => crate::app_icon::AppIcon::parse(name)?,
                    },
                    list_position: match text("list_position").as_str() {
                        "" => self.preferences.list_position,
                        name => crate::layout::ListPosition::parse(name)?,
                    },
                    layout: match text("layout").as_str() {
                        "" => self.preferences.layout,
                        name => crate::layout::Layout::parse(name)?,
                    },
                    columns: self.preferences.columns.clone(),
                    badges: self.preferences.badges,
                    toolbar: self.preferences.toolbar.clone(),
                };
                settings.validate()?;
                settings.apply_fonts(&self.font_config)?;
                settings.save(&self.root)?;

                if (self.preferences.load_remote_images && !settings.load_remote_images)
                    || (self.preferences.trusted_remote_images && !settings.trusted_remote_images)
                {
                    self.image_state.clear_remote();
                }
                let zen_changed = (self.preferences.layout == crate::layout::Layout::Zen)
                    != (settings.layout == crate::layout::Layout::Zen);
                self.query.threaded = settings.threaded;
                self.query.before = None;
                self.collapsed_branches.clear();
                self.expanded.clear();
                self.preferences = settings;
                if zen_changed {
                    self.mark_list_dirty();
                }
                self.configure_workers()?;
                // Re-render without treating a preference change as reading mail.
                if let Some(id) = self.selected.as_ref().map(|detail| detail.summary.id) {
                    let mark_read = self.preferences.mark_read;
                    self.preferences.mark_read = false;
                    let result = self.select(id, false);
                    self.preferences.mark_read = mark_read;
                    result?;
                } else {
                    self.refresh()?;
                }
                if let Some(id) = self.outbox_reader.id {
                    self.select_outbox(id)?;
                }
                self.status = "Settings saved".into();
            },
            "select" | "related" => {
                let related = action == "related";
                let shift = message
                    .get("shift")
                    .and_then(Data::as_bool)
                    .unwrap_or(false);
                let secondary = message
                    .get("secondary")
                    .and_then(Data::as_bool)
                    .unwrap_or(false)
                    || message.get("cmd").and_then(Data::as_bool).unwrap_or(false);
                if let Some(id) = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .filter(|id| *id > 0)
                {
                    self.click_message(MessageId(id as u64), related, shift, secondary)?;
                } else {
                    let had_checked = !self.checked.is_empty();
                    if had_checked {
                        self.clear_checked();
                        self.status.clear();
                    }
                    self.related_focus = related;
                }
            },
            "move" => {
                self.navigate_message(text("value") == "up")?;
            },
            "star" | "unread" => {
                if let Some(detail) = &self.selected {
                    let id = detail.summary.id;
                    let value = if action == "star" {
                        !detail.summary.starred
                    } else {
                        false
                    };
                    let kind = if action == "star" { "flagged" } else { "seen" };
                    self.write_high("toggle_flag", move |archive| {
                        archive.set_flag(id, kind, value)
                    })?;
                    self.flush_messages(&[id])?;
                    let updated = self.archive()?.live_summary(id)?;
                    if let (Some(detail), Some(summary)) = (&mut self.selected, updated)
                        && detail.summary.id == id
                    {
                        detail.summary = summary;
                    }
                    self.refresh()?;
                }
            },
            "compose" | "reply" | "reply_all" | "forward" | "forward_text" | "reply_list"
            | "forward_attachment" | "redirect" | "draft" | "draft_markdown" | "draft_open"
            | "draft_close" | "draft_discard" | "drafts_next" | "drafts_first" => {
                self.handle_draft(&action, &message)?
            },
            "attachments" | "attachment_preview" | "attachment_save" | "message_save"
            | "messages_save" | "draft_attach" | "draft_detach" => {
                self.handle_attachment(&action, &message)?
            },
            "reader_link" | "reader_images" | "reader_remote_images" => {
                self.handle_reader(&action, &message)?
            },
            "reader_zoom" | "reader_source" | "reader_unsubscribe" => {
                self.handle_reader_view(&action, &message)?
            },
            "copy_safety_report" => self.copy_safety_report()?,
            "security_unlock_search"
            | "security_clear_search"
            | "security_index"
            | "reader_decrypt"
            | "security_lookup"
            | "security_remember"
            | "security_details"
            | "draft_protection" => self.handle_security(&action, &message)?,
            "related_first" | "related_next" | "related_sort" | "related_mode" => {
                self.handle_relationship(&action, &message)?
            },
            "identity_save" | "identity_default" | "identity_delete" | "identity_account" => {
                self.handle_identity(&action, &message)?
            },
            "draft_identity" | "draft_signature" | "draft_account" => {
                self.handle_draft(&action, &message)?
            },
            "outbox_open" | "outbox_select" | "outbox_move" | "outbox_first"
            | "outbox_previous" | "outbox_next" | "outbox_cancel" | "outbox_edit"
            | "outbox_retry" | "outbox_verify" | "outbox_sent" | "outbox_history" => {
                self.handle_outbox(&action, &message)?
            },
            "queue" | "queue_only" => {
                if self.demo && action == "queue" {
                    bail!("Sending is disabled in the synthetic demo");
                }
                if self.job.is_some() && action == "queue" {
                    bail!("Wait for the current network operation to finish");
                }
                let draft = self.draft.clone().context("Compose a message first")?;
                anyhow::ensure!(
                    draft.id == text("id"),
                    "This compose view is stale; reopen the intended draft"
                );
                self.queue_draft(
                    draft,
                    action == "queue",
                    QueueSource::SavedDraft { approval: None },
                )?;
            },
            "send" => {
                let id = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .context("Missing outbox id")?;
                let writer = self.writer_handle()?;
                self.launch(move |root, _| {
                    Ok(moonmail_network::send_queued_with_writer(
                        &root, id, writer,
                    )?)
                })?;
            },
            "sync" => {
                self.start_sync()?;
                self.status = "Sync requested".into();
            },
            "cancel_sync" => {
                self.workers.pause();
                self.preferences.sync_paused = true;
                self.preferences.save(&self.root)?;
                self.status = "Automatic sync paused".into();
            },
            "login" | "account_password" | "account_check" | "oauth_client_import" => {
                self.handle_account(&action, &message)?
            },
            "account_update" | "account_offline" | "account_read_only" | "mailbox_schedule"
            | "certificate_probe" | "certificate_trust" | "certificate_cancel"
            | "certificate_forget" => self.handle_account_settings(&action, &message)?,
            "disconnect" => {
                let email = text("account");
                let account =
                    Account::load_for(&self.root, &email)?.context("Choose a connected account")?;
                anyhow::ensure!(
                    !self.demo && self.job.is_none(),
                    "Wait for the current operation before disconnecting"
                );
                let disconnect = self.calendar_slot.begin_disconnect(&account.email)?;
                self.evict_calendar_account(&account.email, true)?;
                self.launch(move |root, _| {
                    let _disconnect = disconnect;
                    Auth::new(Keychain).forget_calendar(account.provider, &account.email)?;
                    Auth::new(Keychain).disconnect(&account.email)?;
                    Account::remove(&root, &account.email)?;
                    Ok(())
                })?;
            },
            "maildir_attach" => {
                let Some(Data::List(paths)) = message.get("paths") else {
                    bail!("Choose a Maildir folder")
                };
                anyhow::ensure!(paths.len() == 1, "Choose one Maildir root");
                let path = PathBuf::from(paths[0].as_str().context("Invalid Maildir path")?);
                let writer = self.writer_handle()?;
                self.launch(move |root, _| {
                    crate::live_maildir::attach_with_writer(&root, &path, &writer)
                })?;
                self.status = "Connecting live Maildir…".into();
            },
            "msgvault_remove" => {
                let account = text("account");
                let writer = self.writer_handle()?;
                self.launch(move |_, _| {
                    writer.write_high_labeled("remove_msgvault", move |archive| {
                        archive.remove_msgvault(&account)
                    })?;
                    Ok(())
                })?;
                self.status = "Removing msgvault account…".into();
            },
            "msgvault_restore" => {
                let writer = self.writer_handle()?;
                self.launch(move |_, _| {
                    writer.write_high_labeled("forget_removed_msgvault", |archive| {
                        archive.forget_removed_msgvault()
                    })?;
                    let database = crate::msgvault::locate()
                        .context("No msgvault archive found in $MSGVAULT_HOME or ~/.msgvault")?;
                    crate::msgvault::detect_with_writer(&database, &writer)?;
                    Ok(())
                })?;
                self.status = "Looking for msgvault accounts…".into();
            },
            "mail_import" => {
                let Some(Data::List(paths)) = message.get("paths") else {
                    bail!("Choose a mail file or directory");
                };
                anyhow::ensure!(paths.len() == 1, "Choose one mail source");
                let path = PathBuf::from(paths[0].as_str().context("Invalid import path")?);
                let writer = self.writer_handle()?;
                self.launch(move |root, _| {
                    crate::mail_import::from_path_with_writer(&path, &root, writer)?;
                    Ok(())
                })?;
                self.status = "Importing local mail…".into();
            },
            "reindex" => {
                self.write_high("reindex", |archive| archive.reset_index())?;
                self.wake_background_workers();
                self.status = "Rebuilding search in bounded batches…".into();
            },
            _ => {},
        }
        self.record_history();
        Ok(())
    }
}
