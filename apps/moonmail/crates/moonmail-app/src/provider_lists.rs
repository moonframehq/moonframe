//! Which list shows, and its order.

use crate::provider::*;

impl Mail {
    pub(super) fn show_list(&mut self, action: Action, message: &Data) -> Result<()> {
        let text = |key| {
            message
                .get(key)
                .and_then(Data::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let mailbox = (action == Action::Folder)
            .then(|| message.get("id").and_then(Data::as_i64))
            .flatten()
            .filter(|id| *id > 0);
        let account = (action == Action::Account).then(|| text("account"));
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
        self.query.unified_inbox = action == Action::Inbox;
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
        if self
            .selected
            .as_ref()
            .is_some_and(|detail| !self.page.rows.iter().any(|row| row.id == detail.summary.id))
        {
            self.clear_reader();
        }
        if self
            .anchor
            .is_some_and(|id| !self.page.rows.iter().any(|row| row.id == id))
        {
            self.anchor = None;
            self.related_before = None;
        }
        Ok(())
    }

    pub(super) fn sort_list(&mut self, message: &Data, had_checked: bool) -> Result<()> {
        let text = |key| {
            message
                .get(key)
                .and_then(Data::as_str)
                .unwrap_or_default()
                .to_owned()
        };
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
        Ok(())
    }
}
