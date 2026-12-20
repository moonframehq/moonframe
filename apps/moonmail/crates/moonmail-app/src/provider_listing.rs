use crate::provider::*;

impl Mail {
    pub(crate) fn is_date_ascending(&self) -> bool {
        self.query.sort == SortField::Date && self.query.ascending
    }

    pub(crate) fn newest_row(&self) -> Option<&moonmail_core::MailSummary> {
        if self.is_date_ascending() {
            self.page.rows.last()
        } else {
            self.page.rows.first()
        }
    }

    pub(crate) fn mark_list_dirty(&mut self) {
        self.list_dirty = true;
        self.list_reverse_only = false;
    }

    pub(crate) fn scroll_to_row_index(&mut self, row: Option<usize>) {
        self.scroll_to_row = row;
        if row.is_some() {
            self.scroll_seq = self.scroll_seq.wrapping_add(1);
        }
    }

    /// Flip a single row's `unread` flag in memory in O(1) without rebuilding
    /// the entire virtual list source.
    pub(crate) fn patch_row_unread(&mut self, id: MessageId, unread: bool) {
        let Some(row) = self.page.rows.iter_mut().find(|row| row.id == id) else {
            return;
        };
        if row.unread == unread {
            return;
        }
        row.unread = unread;
        if !self.list_dirty
            && !self.query.threaded
            && moonframe::ListSource::len(self.list_source.as_ref()) == self.page.rows.len()
        {
            self.list_version = self.list_version.wrapping_add(1);
            self.list_source = Arc::new(self.list_source.with_unread(
                id.0,
                unread,
                self.list_version,
            ));
        } else {
            self.mark_list_dirty();
        }
    }

    pub(crate) fn scroll_to_edge(&mut self) {
        let target = if self.page.rows.is_empty() {
            None
        } else if self.is_date_ascending() {
            Some(self.page.rows.len())
        } else {
            Some(1)
        };
        self.scroll_to_row_index(target);
    }

    pub(crate) fn scroll_to_message(&mut self, id: MessageId) {
        let row = self.visible_row_position(id);
        self.scroll_to_row_index(row);
    }

    fn visible_row_position(&self, id: MessageId) -> Option<usize> {
        if !self.query.threaded || self.expanded.is_empty() {
            return self
                .page
                .rows
                .iter()
                .position(|r| r.id == id)
                .map(|idx| idx + 1);
        }
        let mut idx = 0usize;
        for summary in &self.page.rows {
            idx += 1;
            if summary.id == id {
                return Some(idx);
            }
            if self.expanded.contains_key(&summary.id) {
                let query = self.expanded_query(summary.id);
                let Ok(archive) = self.archive() else {
                    return None;
                };
                let Ok(children) = archive.page(&query, 100) else {
                    return None;
                };
                if children.next.is_some() || query.before.is_some() {
                    idx += 1;
                }
                let mut outlined = Vec::new();
                if self
                    .outline_list_rows(summary.id, &children.rows, &mut outlined)
                    .is_ok()
                {
                    for row in outlined {
                        idx += 1;
                        if matches!(row, crate::list_source::MailListRow::Message(m) if m.id == id.0)
                        {
                            return Some(idx);
                        }
                    }
                }
            }
        }
        None
    }

    pub(crate) fn visible_message_ids(&self) -> Result<Vec<MessageId>> {
        if !self.query.threaded || self.expanded.is_empty() {
            return Ok(self.page.rows.iter().map(|r| r.id).collect());
        }
        let mut ids = Vec::with_capacity(self.page.rows.len());
        for summary in &self.page.rows {
            ids.push(summary.id);
            if self.expanded.contains_key(&summary.id) {
                let query = self.expanded_query(summary.id);
                let children = self.archive()?.page(&query, 100)?;
                let mut outlined = Vec::new();
                self.outline_list_rows(summary.id, &children.rows, &mut outlined)?;
                for row in outlined {
                    if let crate::list_source::MailListRow::Message(m) = row {
                        ids.push(MessageId(m.id));
                    }
                }
            }
        }
        Ok(ids)
    }

    pub(super) fn is_visible_message(&self, id: MessageId) -> Result<bool> {
        if self.page.rows.iter().any(|r| r.id == id) {
            return Ok(true);
        }
        if !self.query.threaded || self.expanded.is_empty() {
            return Ok(false);
        }
        for summary in &self.page.rows {
            if self.expanded.contains_key(&summary.id) {
                let query = self.expanded_query(summary.id);
                let children = self.archive()?.page(&query, 100)?;
                let mut outlined = Vec::new();
                self.outline_list_rows(summary.id, &children.rows, &mut outlined)?;
                if outlined
                    .iter()
                    .any(|row| matches!(row, crate::list_source::MailListRow::Message(m) if m.id == id.0))
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(super) fn has_visible_branch(&self, group: MessageId, id: MessageId) -> Result<bool> {
        if !self.query.threaded
            || !self.expanded.contains_key(&group)
            || !self.page.rows.iter().any(|r| r.id == group)
        {
            return Ok(false);
        }
        let query = self.expanded_query(group);
        let children = self.archive()?.page(&query, 100)?;
        let mut outlined = Vec::new();
        self.outline_list_rows(group, &children.rows, &mut outlined)?;
        Ok(outlined.iter().any(|row| {
            matches!(
                row,
                crate::list_source::MailListRow::Message(m)
                    if m.group == group.0 && m.id == id.0 && m.branch
            )
        }))
    }

    pub(super) fn compute_list_key(&self) -> String {
        use std::hash::{Hash, Hasher};
        let mut list_hash = std::hash::DefaultHasher::new();
        format!("{:?}-{}", self.query, self.search).hash(&mut list_hash);
        // Hash column visibility and order, but not pixel widths, so resizing a
        // column does not reset the message list scroll position on commit.
        for column in &self.preferences.columns.0 {
            (column.field as u8, column.visible).hash(&mut list_hash);
        }
        let mut expanded: Vec<_> = self
            .expanded
            .iter()
            .map(|(id, cursor)| (id.0, cursor.as_ref().map(|cursor| cursor.id.0)))
            .collect();
        expanded.sort_unstable();
        expanded.hash(&mut list_hash);
        self.collapsed_branches.hash(&mut list_hash);
        format!("{:016x}", list_hash.finish())
    }

    pub(super) fn refresh_list_source(&mut self) -> Result<()> {
        if !self.list_dirty {
            return Ok(());
        }
        self.list_version = self.list_version.wrapping_add(1);
        if self.list_reverse_only
            && !self.query.threaded
            && moonframe::ListSource::len(self.list_source.as_ref()) == self.page.rows.len()
        {
            self.list_source = Arc::new(self.list_source.reversed_clone(self.list_version));
        } else {
            let rows = self.build_list_rows()?;
            self.list_source = Arc::new(crate::list_source::MailListSource::new(
                rows,
                self.list_version,
            ));
        }
        self.list_dirty = false;
        self.list_reverse_only = false;
        Ok(())
    }

    pub(super) fn build_list_rows(&self) -> Result<Vec<crate::list_source::MailListRow>> {
        let include_snippet = self.preferences.layout == crate::layout::Layout::Zen;
        let mut rows = Vec::with_capacity(self.page.rows.len());
        for summary in &self.page.rows {
            let expanded = self.query.threaded && self.expanded.contains_key(&summary.id);
            rows.push(crate::list_source::MailListRow::Message(
                crate::list_source::MailMessageRow {
                    id: summary.id.0,
                    sender: summary.sender.clone().into(),
                    subject: summary.subject.clone().into(),
                    snippet: if include_snippet && !summary.snippet.is_empty() {
                        Some(summary.snippet.clone().into())
                    } else {
                        None
                    },
                    recipients: summary.recipients.clone().into(),
                    date: summary.date,
                    unread: summary.unread,
                    starred: summary.starred,
                    attachments: summary.attachments,
                    checked: !self.related_focus && self.checked.contains(&summary.id),
                    thread_count: summary.thread_count,
                    depth: 0,
                    group: summary.id.0,
                    branch: false,
                    expanded,
                    spamsieve_score: None,
                },
            ));
            if expanded {
                let query = self.expanded_query(summary.id);
                let children = self.archive()?.page(&query, 100)?;
                if children.next.is_some() || query.before.is_some() {
                    rows.push(crate::list_source::MailListRow::ThreadPager {
                        id: summary.id.0,
                        thread_more: children.next.is_some(),
                        thread_cursor: query.before.as_ref().map_or(0, |cursor| cursor.id.0),
                    });
                }
                self.outline_list_rows(summary.id, &children.rows, &mut rows)?;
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
                .filter_map(|row| match row {
                    crate::list_source::MailListRow::Message(m) => Some(MessageId(m.id)),
                    crate::list_source::MailListRow::ThreadPager { .. } => None,
                })
                .collect::<Vec<_>>();
            let scores = self.archive()?.spamsieve_scores(&ids)?;
            for row in &mut rows {
                if let crate::list_source::MailListRow::Message(m) = row
                    && let Some(score) = scores.get(&MessageId(m.id))
                {
                    m.spamsieve_score = Some(score.to_string().into());
                }
            }
        }
        Ok(rows)
    }

    fn compute_related_key(&self) -> String {
        format!(
            "{:x}-{:x}-{:?}-{}-{}",
            self.anchor.map_or(0, |id| id.0),
            self.related_before.as_ref().map_or(0, |cursor| cursor.id.0),
            self.related_sort,
            u8::from(self.related_ascending),
            u8::from(self.relationship == Relationship::Thread),
        )
    }

    pub(super) fn is_related_date_ascending(&self) -> bool {
        self.related_sort == SortField::Date && self.related_ascending
    }

    pub(super) fn refresh_related_source(&mut self, related: Option<&moonmail_core::RelatedPage>) {
        // Keep the previous correspondence visible while the next anchor's
        // background query is still in flight so the pane transitions directly
        // old -> new instead of flashing empty/"Loading…".
        if self.anchor.is_some() && related.is_none() {
            return;
        }
        let key = self.compute_related_key();
        let loaded = related.is_some();
        if !self.related_dirty
            && self.related_slot_key == key
            && self.related_slot_loaded == loaded
            && self.related_slot_checked_version == self.checked_version
        {
            return;
        }
        let date_ascending = self.is_related_date_ascending();
        let checked = &self.checked;
        let related_focus = self.related_focus;
        let to_row = |summary: &moonmail_core::MailSummary| {
            crate::list_source::MailListRow::Message(crate::list_source::MailMessageRow {
                id: summary.id.0,
                sender: summary.sender.clone().into(),
                subject: summary.subject.clone().into(),
                snippet: None,
                recipients: summary.recipients.clone().into(),
                date: summary.date,
                unread: summary.unread,
                starred: summary.starred,
                attachments: summary.attachments,
                checked: related_focus && checked.contains(&summary.id),
                thread_count: summary.thread_count,
                depth: 0,
                group: summary.id.0,
                branch: false,
                expanded: false,
                spamsieve_score: None,
            })
        };
        let rows = if let Some(page) = related {
            let mut out = Vec::with_capacity(page.rows.len() + 1);
            if date_ascending {
                out.extend(page.rows.iter().map(to_row));
                out.push(to_row(&page.anchor));
            } else {
                out.push(to_row(&page.anchor));
                out.extend(page.rows.iter().map(to_row));
            }
            out
        } else {
            Vec::new()
        };
        self.related_version = self.related_version.wrapping_add(1);
        self.related_source = Arc::new(crate::list_source::MailListSource::new(
            rows,
            self.related_version,
        ));
        self.related_slot_key = key;
        self.related_slot_loaded = loaded;
        self.related_slot_checked_version = self.checked_version;
        self.related_dirty = false;
    }
}
