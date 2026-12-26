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
        let name = text("action");
        let Some(action) = Action::parse(&name) else {
            tracing::warn!("the mail provider has no action `{name}`");
            return Ok(());
        };
        if matches!(
            action,
            Action::Draft
                | Action::DraftClose
                | Action::DraftDetach
                | Action::DraftAttach
                | Action::DraftIdentity
                | Action::DraftAccount
                | Action::DraftSignature
                | Action::DraftMarkdown
                | Action::DraftProtection
                | Action::Queue
                | Action::QueueOnly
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
            action,
            Action::Folder
                | Action::Account
                | Action::Inbox
                | Action::Filter
                | Action::Next
                | Action::Previous
                | Action::First
                | Action::Sort
                | Action::Threaded
                | Action::Expand
        ) {
            self.clear_checked();
            self.related_focus = false;
        }
        self.update_outbox_active(action);
        match action {
            Action::CalendarOpen
            | Action::CalendarAttach
            | Action::CalendarFolder
            | Action::CalendarLoad
            | Action::CalendarConnect
            | Action::CalendarInvite
            | Action::CalendarAccept => {
                self.handle_calendar(action, &message)?;
            },
            Action::CalendarJump => {
                self.calendar_jump(&message)?;
            },
            Action::CalendarMailAccept => self.accept_mail_invite(&message)?,
            Action::ToggleScramble => self.scrambled = !self.scrambled,
            Action::DryRunClear => {
                self.write_high("clear_dry_runs", |archive| archive.clear_dry_runs())?;
                self.status = "Dry-run log cleared".into();
            },
            Action::PartitionClose => {
                self.partition_panel = false;
                self.calendar_slot.with(|cal| cal.active = false);
                if std::mem::take(&mut self.deferred_mail_refresh) {
                    self.refresh()?;
                }
            },
            Action::People => self.people = self.archive()?.frequent_correspondents(30)?,
            Action::PartitionOpen
            | Action::PartitionField
            | Action::PartitionFirst
            | Action::PartitionNext
            | Action::PartitionChoose => self.handle_partition(action, &message)?,
            Action::AgentRequest => self.handle_agent_request(&message)?,
            Action::AgentAccessToggle
            | Action::AgentKeyCreate
            | Action::AgentKeyRotate
            | Action::AgentKeyRevoke
            | Action::AgentKeyDelete
            | Action::AgentKeyDismiss
            | Action::AgentPermToggle
            | Action::AgentPresetApply
            | Action::AgentUndo => self.handle_agent_settings(action, &message)?,
            Action::RulePreview
            | Action::RuleSave
            | Action::RuleDelete
            | Action::RuleApply
            | Action::RuleFirst
            | Action::RuleNext => self.handle_rule(action, &message)?,
            Action::HookOpen
            | Action::HookPreview
            | Action::HookSave
            | Action::HookDelete
            | Action::HookTest
            | Action::HookPause
            | Action::HookRetry => self.handle_hook(action, &message)?,
            Action::GmailLabelSet
            | Action::KeywordSet
            | Action::KeywordLabel
            | Action::KeywordAccount
            | Action::KeywordNext
            | Action::KeywordFirst
            | Action::KeywordRetry
            | Action::KeywordDiscard => self.handle_keyword(action, &message)?,
            Action::MarkMailboxRead
            | Action::ConfirmEmptyMailbox
            | Action::MailingLists
            | Action::MailboxStyle
            | Action::UnreadBadges => self.handle_mailbox(action, &message)?,
            Action::SpamsieveEvaluate | Action::SpamsieveRescore => {
                anyhow::ensure!(cfg!(target_os = "macos"), "SpamSieve requires macOS");
                let ids = self.move_selection();
                let source = self.query.mailbox;
                let score_only = action == Action::SpamsieveRescore;
                self.write_high("spamsieve_evaluate", move |a| {
                    a.evaluate_spamsieve(&ids, source, score_only)
                })?;
                self.status = "Queued for SpamSieve".into();
            },
            Action::SpamsieveSettings => self.configure_spamsieve(&message)?,
            Action::JunkReportFolder
            | Action::JunkMessages
            | Action::NotJunkMessages
            | Action::MuteThread
            | Action::UnmuteThread
            | Action::MuteArchive => self.handle_junk(action, &message)?,
            Action::HistoryBack | Action::HistoryForward => {
                return self.go_history(action == Action::HistoryBack);
            },
            Action::ToolbarEdit => self.edit_toolbar(&message)?,
            Action::ConfirmEmptyFolder | Action::ConfirmDeleteMessage => {
                self.confirm_expunge(action, &message)?
            },
            Action::RetryDraftUpload => {
                anyhow::ensure!(
                    self.job.is_none(),
                    "Wait for the current Sync before retrying"
                );
                let message_id = text("message_id");
                self.write_high("retry_draft_upload", move |archive| {
                    archive.retry_draft_upload(&message_id)
                })?;
            },
            Action::ExpungeDismiss => {
                let id = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .context("Missing operation")?;
                self.write_high("expunge_dismiss", move |archive| {
                    archive.finish_expunge(id, moonmail_store::DeletionState::Dismissed)
                })?;
            },
            Action::ExpungeRetry => {
                let id = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .context("Missing operation")?;
                self.write_high("expunge_retry", move |archive| {
                    archive.finish_expunge(id, moonmail_store::DeletionState::Queued)
                })?;
            },
            Action::FolderCreate
            | Action::FolderRename
            | Action::FolderDelete
            | Action::FolderCancel
            | Action::FolderDismiss => self.handle_folder_edit(action, &message)?,
            Action::SeekUnread | Action::SeekThread => {
                self.seek_message(text("value") == "up", action == Action::SeekUnread)?;
            },
            Action::ThreadRead | Action::ThreadUnread => self.set_thread_read(action, &message)?,
            Action::SelectionFlag => self.flag_selection(&message)?,
            Action::ToggleSelection => self.toggle_checked(&message)?,
            Action::ClearSelection => {
                self.clear_checked();
                self.status.clear();
            },
            Action::ArchiveMessages
            | Action::TrashMessages
            | Action::MoveMessages
            | Action::ChooseMove
            | Action::ChooseCopy
            | Action::CopyMessages => self.file_selection(action, &message)?,
            Action::SelectAll => self.select_all()?,
            Action::FolderSync => {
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
            Action::FolderRole => {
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
            Action::CancelMove | Action::DismissMove => {
                let id = message
                    .get("id")
                    .and_then(Data::as_i64)
                    .context("Choose a mail operation")?;
                let cancel = action == Action::CancelMove;
                self.write_high("move_operation_update", move |archive| {
                    if cancel {
                        archive.cancel_move(id)
                    } else {
                        archive.dismiss_unknown_move(id)
                    }
                })?;
                self.status = "Mail operation updated".into();
            },
            Action::UndoMove => {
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
            Action::FontsLoad => {
                if self.font_families.is_empty() {
                    self.font_families = crate::fonts::installed();
                }
            },
            Action::FontPreview => {
                let font = crate::fonts::ReaderFont {
                    family: text("family"),
                    size: text("size").parse().context("Enter a font size")?,
                };
                self.preview_font(&font)?;
            },
            Action::AccountDiscover => {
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
            Action::Folder | Action::Account | Action::Inbox => self.show_list(action, &message)?,
            Action::Filter => {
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
            Action::Search => {
                // A search from a view with no mail list (Outbox, Drafts,
                // People…) searches All Messages; see docs/guide.md.
                self.set_search(text("value"), None, text("scope") == "all")?;
                self.scroll_to_edge();
            },
            Action::SearchSave | Action::SearchOpen | Action::SearchDelete => {
                self.handle_search(action, &message)?;
                self.refresh_smart_counts(true)?;
            },
            Action::Next => {
                self.next_page()?;
            },
            Action::Previous => {
                self.previous_page()?;
            },
            Action::First => {
                self.collapsed_branches.clear();
                self.expanded.clear();
                self.query.before = None;
                self.refresh()?;
                self.scroll_to_edge();
            },
            Action::Sort => self.sort_list(&message, had_checked)?,
            Action::Threaded => {
                self.query.threaded = !self.query.threaded;
                self.preferences.threaded = self.query.threaded;
                self.preferences.save(&self.root)?;
                self.query.before = None;
                self.collapsed_branches.clear();
                self.expanded.clear();
                self.refresh()?;
                self.scroll_to_edge();
            },
            Action::Expand => {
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
            Action::ThreadBranch => {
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
            Action::ThreadFirst | Action::ThreadNext => {
                self.handle_thread_page(action, &message)?;
                self.mark_list_dirty();
            },
            Action::ColumnsEdit => self.edit_columns(&message)?,
            Action::FolderSpacing => self.set_folder_spacing(&message)?,
            Action::ListPosition => self.set_list_position(&message)?,
            Action::Layout => self.set_layout(&message)?,
            Action::SettingsSave => self.save_settings(&message)?,
            Action::Select | Action::Related => {
                let related = action == Action::Related;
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
            Action::Move => {
                if self.outbox_active {
                    self.handle_outbox(Action::OutboxMove, &message)?;
                } else {
                    self.navigate_message(text("value") == "up")?;
                }
            },
            Action::Star | Action::Unread => {
                if let Some(detail) = &self.selected {
                    let id = detail.summary.id;
                    let value = if action == Action::Star {
                        !detail.summary.starred
                    } else {
                        false
                    };
                    let kind = if action == Action::Star {
                        "flagged"
                    } else {
                        "seen"
                    };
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
            Action::Compose
            | Action::Reply
            | Action::ReplyAll
            | Action::Forward
            | Action::ForwardText
            | Action::ReplyList
            | Action::ForwardAttachment
            | Action::Redirect
            | Action::Draft
            | Action::DraftMarkdown
            | Action::DraftOpen
            | Action::DraftClose
            | Action::DraftDiscard
            | Action::DraftsNext
            | Action::DraftsFirst => self.handle_draft(action, &message)?,
            Action::Attachments
            | Action::AttachmentPreview
            | Action::AttachmentSave
            | Action::MessageSave
            | Action::MessagesSave
            | Action::DraftAttach
            | Action::DraftDetach => self.handle_attachment(action, &message)?,
            Action::ReaderLink | Action::ReaderImages | Action::ReaderRemoteImages => {
                self.handle_reader(action, &message)?
            },
            Action::ReaderZoom | Action::ReaderSource | Action::ReaderUnsubscribe => {
                self.handle_reader_view(action, &message)?
            },
            Action::CopySafetyReport => self.safety_report_copied(),
            Action::SecurityUnlockSearch
            | Action::SecurityClearSearch
            | Action::SecurityIndex
            | Action::ReaderDecrypt
            | Action::SecurityLookup
            | Action::SecurityRemember
            | Action::SecurityDetails
            | Action::DraftProtection => self.handle_security(action, &message)?,
            Action::RelatedFirst
            | Action::RelatedNext
            | Action::RelatedSort
            | Action::RelatedMode => self.handle_relationship(action, &message)?,
            Action::IdentitySave
            | Action::IdentityDefault
            | Action::IdentityDelete
            | Action::IdentityAccount => self.handle_identity(action, &message)?,
            Action::DraftIdentity | Action::DraftSignature | Action::DraftAccount => {
                self.handle_draft(action, &message)?
            },
            Action::OutboxOpen
            | Action::OutboxSelect
            | Action::OutboxMove
            | Action::OutboxFirst
            | Action::OutboxPrevious
            | Action::OutboxNext
            | Action::OutboxCancel
            | Action::OutboxEdit
            | Action::OutboxRetry
            | Action::OutboxVerify
            | Action::OutboxSent
            | Action::OutboxHistory => self.handle_outbox(action, &message)?,
            Action::Queue | Action::QueueOnly => {
                if self.demo && action == Action::Queue {
                    bail!("Sending is disabled in the synthetic demo");
                }
                if self.job.is_some() && action == Action::Queue {
                    bail!("Wait for the current network operation to finish");
                }
                let draft = self.draft.clone().context("Compose a message first")?;
                anyhow::ensure!(
                    draft.id == text("id"),
                    "This compose view is stale; reopen the intended draft"
                );
                self.queue_draft(
                    draft,
                    action == Action::Queue,
                    QueueSource::SavedDraft { approval: None },
                )?;
            },
            Action::Send => {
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
            Action::Sync => {
                self.start_sync()?;
                self.status = "Sync requested".into();
            },
            Action::CancelSync => {
                self.workers.pause();
                self.preferences.sync_paused = true;
                self.preferences.save(&self.root)?;
                self.status = "Automatic sync paused".into();
            },
            Action::Login
            | Action::AccountPassword
            | Action::AccountCheck
            | Action::OauthClientImport => self.handle_account(action, &message)?,
            Action::AccountUpdate
            | Action::AccountOffline
            | Action::AccountReadOnly
            | Action::MailboxSchedule
            | Action::CertificateProbe
            | Action::CertificateTrust
            | Action::CertificateCancel
            | Action::CertificateForget => self.handle_account_settings(action, &message)?,
            Action::Disconnect => {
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
            Action::MaildirAttach => self.attach_maildir(&message)?,
            Action::MsgvaultRemove => self.remove_msgvault(&message)?,
            Action::MsgvaultRestore => self.restore_msgvault()?,
            Action::MailImport => self.import_mail(&message)?,
            Action::Reindex => {
                self.write_high("reindex", |archive| archive.reset_index())?;
                self.wake_background_workers();
                self.status = "Rebuilding search in bounded batches…".into();
            },
            // The calendar provider's own.
            Action::CalendarLeave => {},
        }
        self.record_history();
        Ok(())
    }
}
