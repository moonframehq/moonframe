//! What the message list does when asked: page, filter, thread, select.

use {
    super::actions::{id, text},
    crate::provider::*,
};

impl Mail {
    /// Leave the partition panel, showing the mail that arrived meanwhile.
    pub(super) fn close_partitions(&mut self) -> Result<()> {
        self.partition_panel = false;
        self.calendar_slot.with(|cal| cal.active = false);
        if std::mem::take(&mut self.deferred_mail_refresh) {
            self.refresh()?;
        }
        Ok(())
    }

    /// Show only unread or starred messages, or all of them.
    pub(super) fn filter_list(&mut self, message: &Data) -> Result<()> {
        self.collapsed_branches.clear();
        self.expanded.clear();
        self.query.before = None;
        self.query.filter = match text(message, "value").as_str() {
            "unread" => ViewFilter::Unread,
            "starred" => ViewFilter::Starred,
            _ => ViewFilter::All,
        };
        self.refresh()?;
        self.scroll_to_edge();
        self.retarget_reader();
        Ok(())
    }

    /// Back to the first page of the list.
    pub(super) fn first_page(&mut self) -> Result<()> {
        self.collapsed_branches.clear();
        self.expanded.clear();
        self.query.before = None;
        self.refresh()?;
        self.scroll_to_edge();
        Ok(())
    }

    /// Group the list by thread, or stop.
    pub(super) fn toggle_threaded(&mut self) -> Result<()> {
        self.query.threaded = !self.query.threaded;
        self.preferences.threaded = self.query.threaded;
        self.preferences.save(&self.root)?;
        self.query.before = None;
        self.collapsed_branches.clear();
        self.expanded.clear();
        self.refresh()?;
        self.scroll_to_edge();
        Ok(())
    }

    /// Open a row's thread in the list, or close it.
    pub(super) fn expand_thread(&mut self, message: &Data) -> Result<()> {
        let Some(id) = clicked(message) else {
            return Ok(());
        };
        let is_thread = self
            .page
            .rows
            .iter()
            .any(|row| row.id == id && row.thread_count > 1);
        if is_thread && self.expanded.remove(&id).is_none() {
            self.ensure_prepared_search()?;
            self.expanded.insert(id, None);
        }
        self.mark_list_dirty();
        Ok(())
    }

    /// Fold or unfold the replies under one message of an open thread.
    pub(super) fn toggle_branch(&mut self, message: &Data) -> Result<()> {
        let group = MessageId(
            message
                .get("group")
                .and_then(Data::as_i64)
                .context("Missing thread")? as u64,
        );
        let id = MessageId(id(message, "Missing branch")? as u64);
        anyhow::ensure!(
            self.has_visible_branch(group, id)?,
            "This thread branch is no longer visible"
        );
        if !self.collapsed_branches.remove(&(group, id)) {
            self.collapsed_branches.insert((group, id));
        }
        self.clear_checked();
        self.mark_list_dirty();
        Ok(())
    }

    /// A click in the list or the related mail: on a message, or beside them.
    pub(super) fn select_clicked(&mut self, action: Action, message: &Data) -> Result<()> {
        let related = action == Action::Related;
        let held = |key| message.get(key).and_then(Data::as_bool).unwrap_or(false);
        if let Some(id) = clicked(message) {
            let secondary = held("secondary") || held("cmd");
            return self.click_message(id, related, held("shift"), secondary);
        }
        if !self.checked.is_empty() {
            self.clear_checked();
            self.status.clear();
        }
        self.related_focus = related;
        Ok(())
    }

    /// Star the open message (or take its star off), or mark it unread.
    pub(super) fn flag_selected(&mut self, action: Action) -> Result<()> {
        let Some(detail) = &self.selected else {
            return Ok(());
        };
        let id = detail.summary.id;
        let (kind, value) = match action {
            Action::Star => ("flagged", !detail.summary.starred),
            _ => ("seen", false),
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
        self.refresh()
    }
}

/// The message a click names; none for one beside the rows.
fn clicked(message: &Data) -> Option<MessageId> {
    message
        .get("id")
        .and_then(Data::as_i64)
        .filter(|id| *id > 0)
        .map(|id| MessageId(id as u64))
}
