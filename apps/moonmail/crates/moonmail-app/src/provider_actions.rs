use crate::provider::*;

impl Mail {
    pub(super) fn handle(&mut self, message: Data) -> Result<()> {
        let name = text(&message, "action");
        let Some(action) = Action::parse(&name) else {
            tracing::warn!("the mail provider has no action `{name}`");
            return Ok(());
        };
        self.load_addressed_draft(action, &message)?;
        let had_checked = !self.checked.is_empty();
        if changes_list(action) {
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
            Action::PartitionClose => self.close_partitions()?,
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
                self.evaluate_spamsieve(action)?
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
            Action::RetryDraftUpload => self.retry_draft_upload(&message)?,
            Action::ExpungeDismiss | Action::ExpungeRetry => {
                self.settle_expunge(action, &message)?
            },
            Action::FolderCreate
            | Action::FolderRename
            | Action::FolderDelete
            | Action::FolderCancel
            | Action::FolderDismiss => self.handle_folder_edit(action, &message)?,
            Action::SeekUnread | Action::SeekThread => {
                self.seek_message(
                    text(&message, "value") == "up",
                    action == Action::SeekUnread,
                )?;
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
            Action::FolderSync => self.set_folder_sync(&message)?,
            Action::FolderRole => self.set_folder_role(&message)?,
            Action::CancelMove | Action::DismissMove => self.settle_move(action, &message)?,
            Action::UndoMove => self.undo_move(&message)?,
            Action::FontsLoad => {
                if self.font_families.is_empty() {
                    self.font_families = crate::fonts::installed();
                }
            },
            Action::FontPreview => {
                let font = crate::fonts::ReaderFont {
                    family: text(&message, "family"),
                    size: text(&message, "size")
                        .parse()
                        .context("Enter a font size")?,
                };
                self.preview_font(&font)?;
            },
            Action::AccountDiscover => self.discover_account(&message)?,
            Action::Folder | Action::Account | Action::Inbox => self.show_list(action, &message)?,
            Action::Filter => self.filter_list(&message)?,
            Action::Search => {
                // A search from a view with no mail list (Outbox, Drafts,
                // People…) searches All Messages; see docs/guide.md.
                self.set_search(
                    text(&message, "value"),
                    None,
                    text(&message, "scope") == "all",
                )?;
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
            Action::First => self.first_page()?,
            Action::Sort => self.sort_list(&message, had_checked)?,
            Action::Threaded => self.toggle_threaded()?,
            Action::Expand => self.expand_thread(&message)?,
            Action::ThreadBranch => self.toggle_branch(&message)?,
            Action::ThreadFirst | Action::ThreadNext => {
                self.handle_thread_page(action, &message)?;
                self.mark_list_dirty();
            },
            Action::ColumnsEdit => self.edit_columns(&message)?,
            Action::FolderSpacing => self.set_folder_spacing(&message)?,
            Action::ListPosition => self.set_list_position(&message)?,
            Action::Layout => self.set_layout(&message)?,
            Action::SettingsSave => self.save_settings(&message)?,
            Action::Select | Action::Related => self.select_clicked(action, &message)?,
            Action::Move => {
                if self.outbox_active {
                    self.handle_outbox(Action::OutboxMove, &message)?;
                } else {
                    self.navigate_message(text(&message, "value") == "up")?;
                }
            },
            Action::Star | Action::Unread => self.flag_selected(action)?,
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
            Action::Queue | Action::QueueOnly => self.queue_open_draft(action, &message)?,
            Action::Send => self.send_queued(&message)?,
            Action::Sync => {
                self.start_sync()?;
                self.status = "Sync requested".into();
            },
            Action::CancelSync => self.pause_sync()?,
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
            Action::Disconnect => self.disconnect_account(&message)?,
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

    /// Work on the draft of the composer window that sent `action`, when it is
    /// not the one already open.
    fn load_addressed_draft(&mut self, action: Action, message: &Data) -> Result<()> {
        if !names_draft(action) {
            return Ok(());
        }
        let id = text(message, "id");
        if self.draft.as_ref().is_some_and(|draft| draft.id == id) {
            return Ok(());
        }
        let in_window = self
            .composers
            .as_ref()
            .is_some_and(|windows| windows.contains(&id));
        if in_window {
            self.draft = self.archive()?.draft(&id)?;
        }
        Ok(())
    }
}

/// The word `message` gives for `key`, empty when it gives none.
pub(super) fn text(message: &Data, key: &str) -> String {
    message
        .get(key)
        .and_then(Data::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The `id` of `message`, or an error saying `missing`.
pub(super) fn id(message: &Data, missing: &'static str) -> Result<i64> {
    message.get("id").and_then(Data::as_i64).context(missing)
}

/// Whether `action` is about the draft its message names.
fn names_draft(action: Action) -> bool {
    matches!(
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
    )
}

/// Whether `action` shows other rows, so the checked ones no longer apply.
fn changes_list(action: Action) -> bool {
    matches!(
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
    )
}
