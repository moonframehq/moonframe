//! Work queued for the server: folders, moves, deletions and sending.

use {
    super::actions::{id, text},
    crate::provider::*,
};

impl Mail {
    /// Upload a draft again after the server refused it.
    pub(super) fn retry_draft_upload(&mut self, message: &Data) -> Result<()> {
        anyhow::ensure!(
            self.job.is_none(),
            "Wait for the current Sync before retrying"
        );
        let message_id = text(message, "message_id");
        self.write_high("retry_draft_upload", move |archive| {
            archive.retry_draft_upload(&message_id)
        })?;
        Ok(())
    }

    /// Dismiss a deletion that did not go through, or queue it again.
    pub(super) fn settle_expunge(&mut self, action: Action, message: &Data) -> Result<()> {
        let id = id(message, "Missing operation")?;
        let (operation, state) = match action {
            Action::ExpungeRetry => ("expunge_retry", moonmail_store::DeletionState::Queued),
            _ => ("expunge_dismiss", moonmail_store::DeletionState::Dismissed),
        };
        self.write_high(operation, move |archive| archive.finish_expunge(id, state))?;
        Ok(())
    }

    /// Choose whether an IMAP folder syncs.
    pub(super) fn set_folder_sync(&mut self, message: &Data) -> Result<()> {
        let id = id(message, "Choose a folder")?;
        let enabled = message
            .get("enabled")
            .and_then(Data::as_bool)
            .context("Choose sync preference")?;
        let account = text(message, "account");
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
        Ok(())
    }

    /// Say which folder is the Archive, Trash and so on, or leave it to the server.
    pub(super) fn set_folder_role(&mut self, message: &Data) -> Result<()> {
        let id = id(message, "Choose a folder")?;
        let role = match text(message, "role").as_str() {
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
        Ok(())
    }

    /// Cancel a queued move, or dismiss one whose outcome is unknown.
    pub(super) fn settle_move(&mut self, action: Action, message: &Data) -> Result<()> {
        let id = id(message, "Choose a mail operation")?;
        let cancel = action == Action::CancelMove;
        self.write_high("move_operation_update", move |archive| {
            if cancel {
                archive.cancel_move(id)
            } else {
                archive.dismiss_unknown_move(id)
            }
        })?;
        self.status = "Mail operation updated".into();
        Ok(())
    }

    /// Send a moved message back to the folder it came from.
    pub(super) fn undo_move(&mut self, message: &Data) -> Result<()> {
        let id = id(message, "Choose a mail operation")?;
        let folder =
            self.write_high("move_operation_undo", move |archive| archive.undo_move(id))?;
        self.related_dirty = true;
        self.refresh()?;
        self.status = format!("Undone: the message goes back to {folder}");
        Ok(())
    }

    /// Put the open draft in the Outbox, sending it at once for `Queue`.
    pub(super) fn queue_open_draft(&mut self, action: Action, message: &Data) -> Result<()> {
        if self.demo && action == Action::Queue {
            bail!("Sending is disabled in the synthetic demo");
        }
        if self.job.is_some() && action == Action::Queue {
            bail!("Wait for the current network operation to finish");
        }
        let draft = self.draft.clone().context("Compose a message first")?;
        anyhow::ensure!(
            draft.id == text(message, "id"),
            "This compose view is stale; reopen the intended draft"
        );
        self.queue_draft(
            draft,
            action == Action::Queue,
            QueueSource::SavedDraft { approval: None },
        )?;
        Ok(())
    }

    /// Send one message waiting in the Outbox.
    pub(super) fn send_queued(&mut self, message: &Data) -> Result<()> {
        let id = id(message, "Missing outbox id")?;
        let writer = self.writer_handle()?;
        self.launch(move |root, _| {
            Ok(moonmail_network::send_queued_with_writer(
                &root, id, writer,
            )?)
        })?;
        Ok(())
    }
}
