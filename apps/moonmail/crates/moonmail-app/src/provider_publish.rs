use crate::provider::*;

impl Mail {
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
            snapshot::calendar_snapshot(&self.calendar_slot, snapshot);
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
