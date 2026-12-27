//! Flagging, checking and moving messages of the list.

use crate::provider::*;

impl Mail {
    pub(super) fn set_thread_read(&mut self, action: Action, message: &Data) -> Result<()> {
        let id = self
            .selected
            .as_ref()
            .context("Select a message first")?
            .summary
            .id;
        if let Some(expected) = message.get("id").and_then(Data::as_i64) {
            anyhow::ensure!(expected == id.0 as i64, "Thread selection changed");
        }
        let seen = action == Action::ThreadRead;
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
        Ok(())
    }

    pub(super) fn flag_selection(&mut self, message: &Data) -> Result<()> {
        let text = |key| {
            message
                .get(key)
                .and_then(Data::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let ids = self.move_selection();
        self.validate_move_choice(message, &ids)?;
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
        Ok(())
    }

    pub(super) fn toggle_checked(&mut self, message: &Data) -> Result<()> {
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
        Ok(())
    }

    pub(super) fn file_selection(&mut self, action: Action, message: &Data) -> Result<()> {
        let ids = self.move_selection();
        anyhow::ensure!(!ids.is_empty(), "Select a message first");
        if action == Action::ChooseMove || action == Action::ChooseCopy {
            self.validate_move_choice(message, &ids)?;
        }
        let target = match action {
            Action::ArchiveMessages => moonmail_store::MoveTarget::Role(MailboxRole::Archive),
            Action::TrashMessages => moonmail_store::MoveTarget::Role(MailboxRole::Trash),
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
        let copying = action == Action::ChooseCopy || action == Action::CopyMessages;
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
        Ok(())
    }
}
