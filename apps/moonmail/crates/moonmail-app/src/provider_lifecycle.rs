use crate::provider::*;

impl Mail {
    pub(super) fn start_maildir(&mut self) -> Result<()> {
        if self.maildir.is_none() && !self.archive()?.maildir_accounts()?.is_empty() {
            self.maildir = Some(crate::live_maildir::Worker::start(
                self.root.clone(),
                self.writer_handle()?,
            )?);
        }
        if self.msgvault.is_none() && !self.archive()?.msgvault_accounts()?.is_empty() {
            self.msgvault = Some(crate::msgvault::Worker::start(
                self.root.clone(),
                self.writer_handle()?,
            )?);
        }
        Ok(())
    }

    pub(super) fn initialize(&mut self) -> Result<()> {
        // Start the single in-process prioritized ArchiveWriter thread first
        // (runs schema migrations before returning), then open provider:mail's
        // own Archive connection strictly read-only (with TEMP search tables).
        let writer = ArchiveWriter::start(&self.root)?;
        let handle = writer.handle();
        let archive = Archive::open_read_only_searchable(&self.root)?;
        self.preferences = crate::fonts::Preferences::load(&self.root)?;
        self.spamsieve.enabled = archive.spamsieve_settings()?.enabled;

        self.query.threaded = self.preferences.threaded;
        self.query.sort = self.preferences.sort;
        self.query.ascending = self.preferences.sort_ascending;
        self.related_ascending = self.preferences.related_ascending;
        self.index = Some(crate::local::open_index_with_writer(&self.root, &handle)?);
        self.boxes.styles = crate::mailbox_styles::Styles::load(&self.root)?;
        self.draft = archive.latest_draft()?;
        self.writer_handle = Some(handle);
        self.writer = Some(writer);
        self.archive = Some(archive);
        #[cfg(not(test))]
        {
            self.start_background();
            self.start_hooks()?;
        }
        self.watch_outside()?;
        self.start_maildir()?;
        if self.preferences.sync_paused {
            self.workers.pause();
        }
        self.configure_workers()?;
        self.reader_dir = Some(
            tempfile::Builder::new()
                .prefix("reader-")
                .tempdir_in(&self.root)?,
        );
        self.refresh()?;
        if let Some(id) = self.newest_row().map(|row| row.id) {
            self.select(id, true)?;
        }
        self.scroll_to_edge();
        self.record_history();
        if let Err(error) = self.prewarm_calendar() {
            self.error = format!("Could not restore calendar source: {error:#}");
        }
        Ok(())
    }
}

impl Drop for Mail {
    /// Ensure Cmd-Q / provider teardown finishes immediately:
    /// 1. Signal and detach all network/sync/indexing/background workers first so
    ///    nothing blocks on IMAP IDLE, HTTP sockets, or 256-blob FTS5 batches.
    /// 2. Close `provider:mail`'s own read-only SQLite handles before checkpointing.
    /// 3. Drain any queued interactive `write_high` mutations and run a zero-wait
    ///    WAL checkpoint on `ArchiveWriter`, bounded to 50 ms total.
    fn drop(&mut self) {
        if let Some(watchdog) = self.watchdog.take() {
            watchdog.set_idle();
        }
        self.workers.stop_and_detach();
        self.stop_hooks();
        self.maildir = None;
        self.msgvault = None;
        self.job = None;
        self.discovery_job = None;
        if let Some(worker) = self.reader_worker.take() {
            worker.cancel(u64::MAX);
        }
        if let Some(worker) = self.background.take() {
            worker.cancel_search(u64::MAX);
        }
        if let Some(mut indexer) = self.search_indexer.take() {
            indexer.stop_and_detach();
        }
        self.archive = None;
        self.index = None;
        self.writer_handle = None;
        if let Some(mut writer) = self.writer.take() {
            writer.shutdown_fast(std::time::Duration::from_millis(50));
        }
    }
}

const WATCHDOG_IDLE_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

impl Mail {
    fn has_active_work(&self) -> bool {
        self.job.is_some()
            || self.discovery_job.is_some()
            || self.reader_pending_gen.is_some()
            || self.related_cache.has_pending()
            || self.deferred_mail_refresh
    }

    fn mark_watchdog_active(&mut self) {
        let now = std::time::Instant::now();
        self.last_watchdog_activity = Some(now);
        if self.watchdog_idle {
            self.watchdog_idle = false;
            if let Some(watchdog) = &self.watchdog {
                watchdog.beat();
                self.last_watchdog_beat = Some(now);
            }
        }
    }

    fn beat_watchdog(&mut self) {
        let Some(watchdog) = &self.watchdog else {
            return;
        };
        let due = self
            .last_watchdog_beat
            .is_none_or(|at| at.elapsed() >= crate::diagnostics::watchdog::HEARTBEAT_INTERVAL);
        if due {
            watchdog.beat();
            self.last_watchdog_beat = Some(std::time::Instant::now());
        }
    }

    pub(super) fn arm_watchdog_for_work(
        &mut self,
    ) -> Option<crate::diagnostics::watchdog::WorkGuard> {
        self.mark_watchdog_active();
        self.watchdog
            .as_ref()
            .map(crate::diagnostics::watchdog::WatchdogHandle::enter_action)
    }

    fn park_watchdog_if_idle(&mut self, changed: bool) {
        if changed || self.has_active_work() {
            self.mark_watchdog_active();
            return;
        }
        if !self.watchdog_idle
            && self
                .last_watchdog_activity
                .is_none_or(|at| at.elapsed() >= WATCHDOG_IDLE_GRACE)
        {
            if let Some(watchdog) = &self.watchdog {
                watchdog.set_idle();
            }
            self.watchdog_idle = true;
            self.last_watchdog_beat = None;
        }
    }
}

impl Native for Mail {
    fn start(&mut self, host: &Handle) -> std::result::Result<(), String> {
        let _guard = self
            .watchdog
            .as_ref()
            .map(crate::diagnostics::watchdog::WatchdogHandle::enter_start);
        if let Some(report) = self.prior_crash_report.take() {
            tracing::warn!(
                target: "moonmail::diagnostics",
                report = %report.display(),
                "previous Moonmail run recorded a crash report"
            );
        }
        let wake_host = host.clone();
        self.wake = Arc::new(move || wake_host.wake());
        let result = self
            .initialize()
            .and_then(|()| self.publish(host))
            .map_err(|error| format!("{error:#}"));
        if result.is_ok() {
            self.mark_watchdog_active();
        }
        result
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if message.as_str() == Some("agent_instructions") {
            host.send(
                from,
                Data::map([(
                    "instructions",
                    Data::from(crate::agent::workspace::instructions()),
                )]),
            );
            return;
        }
        let name = message
            .get("action")
            .and_then(Data::as_str)
            .unwrap_or_default()
            .to_owned();
        let action = Action::parse(&name);
        let _guard = self
            .watchdog
            .as_ref()
            .map(crate::diagnostics::watchdog::WatchdogHandle::enter_action);
        self.mark_watchdog_active();
        let had_error = !self.error.is_empty();
        if action != Some(Action::ToggleScramble) {
            self.error.clear();
        }
        // Calendar navigation and view switches do not touch the mail archive, so
        // patch only the calendar slice of the cached snapshot to keep them instant.
        if let Some(
            action @ (Action::CalendarOpen
            | Action::CalendarJump
            | Action::CalendarAttach
            | Action::CalendarFolder
            | Action::CalendarLoad
            | Action::CalendarConnect
            | Action::CalendarInvite
            | Action::CalendarAccept),
        ) = action
        {
            let result = if action == Action::CalendarJump {
                self.calendar_jump(&message)
            } else {
                self.handle_calendar(action, &message)
            };
            let changed = match result {
                Ok(changed) => changed,
                Err(error) => {
                    self.error = format!("{error:#}");
                    true
                },
            };
            if (changed || had_error)
                && let Err(error) = self.publish_calendar(host)
            {
                host.fail(format!("{error:#}"));
            }
            return;
        }
        let action_name = name.clone();
        let mut laps = crate::perf::Laps::new("action").detail(name);
        let window = self.composer_window_event(&message);
        let window_id = message.get("id").and_then(Data::as_str).map(str::to_owned);
        if let Err(error) = self.handle(message) {
            self.error = format!("{error:#}");
        }
        laps.lap("handle");
        // Give the reader and Correspondence workers a brief shared rendezvous
        // (up to 20 ms total) so fast local clicks land with both the new
        // message body and new Correspondence on the very first publish.
        let rendezvous_deadline = std::time::Instant::now() + std::time::Duration::from_millis(20);
        if let Some(generation) = self.reader_pending_gen
            && let Some(worker) = &self.reader_worker
            && let Some(remaining) =
                rendezvous_deadline.checked_duration_since(std::time::Instant::now())
        {
            worker.wait_generation(generation, remaining);
            let _ = self.poll_reader();
        }
        if self.related_cache.has_pending()
            && let Some(worker) = &self.background
            && let Some(remaining) =
                rendezvous_deadline.checked_duration_since(std::time::Instant::now())
        {
            worker.wait_related(self.related_cache.pending_generation(), remaining);
            let _ = self.poll_background();
        }
        laps.lap("reader+related rendezvous");
        let defer_close = window == Some("close")
            && self.security.protecting()
            && matches!(action_name.as_str(), "queue" | "queue_only");
        if let Err(error) = self.publish(host) {
            host.fail(format!("{error:#}"));
        } else {
            if let Some(saved) = self.hooks.last_saved.take() {
                host.send(
                    from,
                    Data::map([("hook_saved", outside::data_from_json(saved))]),
                );
            }
            if self.error.is_empty()
                && !defer_close
                && let Some(event) = window
                && let Err(error) = self.composer_event(host, event, window_id.as_deref())
            {
                host.fail(error.to_string());
            }
        }
    }

    fn tick(&mut self, host: &Handle) {
        let mut tick_guard = if !self.watchdog_idle || self.has_active_work() {
            self.beat_watchdog();
            self.watchdog
                .as_ref()
                .map(crate::diagnostics::watchdog::WatchdogHandle::enter_tick)
        } else {
            None
        };
        // Names the step when a tick stalls the UI thread.
        let mut laps = crate::perf::Laps::new("tick").quiet();
        let mut mail_changed = false;
        let mut calendar_changed = false;
        let mut other_changed = match self.poll_images() {
            Ok(changed) => changed,
            Err(error) => {
                self.error = format!("{error:#}");
                true
            },
        };
        other_changed |= self.poll_body_fetch().unwrap_or_else(|error| {
            self.error = format!("{error:#}");
            true
        });
        laps.lap("images");
        calendar_changed |= self.poll_calendar_folder().unwrap_or_else(|e| {
            self.error = format!("{e:#}");
            true
        });
        calendar_changed |= self.poll_calendar_remote().unwrap_or_else(|e| {
            self.error = format!("{e:#}");
            true
        });
        laps.lap("calendar");
        other_changed |= self.poll_unsubscribe();
        other_changed |= self.poll_security().unwrap_or_else(|error| {
            self.error = format!("{error:#}");
            true
        });
        laps.lap("unsubscribe+security");
        let mut done = false;
        let mut sync_changed = false;
        if let Some(receiver) = &self.discovery_job {
            match receiver.try_recv() {
                Ok(result) => {
                    match result {
                        Ok(discovery) => self.discovery = Some(discovery),
                        Err(error) => self.discovery_error = error,
                    }
                    self.discovery_job = None;
                    other_changed = true;
                },
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.discovery_error =
                        "Provider lookup stopped. Choose from the list or try again.".into();
                    self.discovery_job = None;
                    other_changed = true;
                },
                Err(mpsc::TryRecvError::Empty) => {},
            }
        }
        if let Some(receiver) = &self.job {
            loop {
                let event = match receiver.try_recv() {
                    Ok(event) => event,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if !done {
                            self.error =
                                "Network worker stopped unexpectedly; use Sync to retry".into();
                            other_changed = true;
                            sync_changed = true;
                            done = true;
                        }
                        break;
                    },
                };
                match event {
                    Event::Progress(status) => {
                        self.status = status;
                        sync_changed = true;
                        if self.sync_slice.is_none() {
                            other_changed = true;
                        }
                    },
                    Event::CertificateRefused => {
                        self.certificates.refused();
                        other_changed = true;
                    },
                    Event::Certificates(email, found) => {
                        self.certificates.found(email, found);
                        other_changed = true;
                    },
                    Event::Done(result) => {
                        sync_changed = true;
                        done = true;
                        match result {
                            Ok(()) => self.status = "Operation completed".into(),
                            Err(error) => {
                                // The UI error chain can contain private server response text.
                                tracing::warn!("operation stopped");
                                self.status = "Operation stopped".into();
                                self.error = error;
                            },
                        }
                        mail_changed = true;
                    },
                }
            }
        }
        if done {
            self.job = None;
            sync_changed = true;
            if let Err(error) = self.configure_workers().and_then(|()| self.start_maildir()) {
                self.error = format!("{error:#}");
                other_changed = true;
            }
        }
        laps.lap("jobs");
        let mut maildir_changed = false;
        if let Some(worker) = &self.maildir {
            for event in worker.events.try_iter() {
                mail_changed = true;
                maildir_changed = true;
                sync_changed = true;
                self.prepared_search = None;
                match event {
                    Ok(()) => {
                        if self.status == "Retrying live Maildir" {
                            self.error.clear();
                        }
                        self.status = "Live Maildir updated".into();
                    },
                    Err(error) => {
                        self.status = "Retrying live Maildir".into();
                        self.error = error;
                    },
                }
            }
        }
        if let Some(worker) = &self.msgvault {
            for event in worker.events.try_iter() {
                match event {
                    crate::msgvault::Event::Progress(status) => {
                        self.status = status;
                        sync_changed = true;
                        if self.sync_slice.is_none() {
                            other_changed = true;
                        }
                    },
                    crate::msgvault::Event::Updated => {
                        mail_changed = true;
                        maildir_changed = true;
                        sync_changed = true;
                        self.prepared_search = None;
                        if self.status == "Retrying msgvault" {
                            self.error.clear();
                        }
                        self.status = "msgvault mirrored".into();
                    },
                    crate::msgvault::Event::Failed(error) => {
                        mail_changed = true;
                        maildir_changed = true;
                        sync_changed = true;
                        self.prepared_search = None;
                        self.status = "Retrying msgvault".into();
                        self.error = error;
                    },
                }
            }
        }
        laps.lap("maildir+msgvault");
        let run_slow = mail_changed
            || self
                .last_slow_tick
                .is_none_or(|at| at.elapsed() >= std::time::Duration::from_millis(250));
        if run_slow {
            self.last_slow_tick = Some(std::time::Instant::now());
            let outside = match self.outside_changes() {
                Ok(outside) => outside,
                Err(error) => {
                    self.error = format!("{error:#}");
                    other_changed = true;
                    false
                },
            };
            mail_changed |= outside;
            maildir_changed |= outside;
            laps.lap("outside");
        }
        if maildir_changed {
            self.reader_cache.invalidate_all();
            self.wake_background_workers();
        }
        if maildir_changed
            && let Some(selected) = &mut self.selected
            && let Some(archive) = &self.archive
        {
            match archive.live_summary(selected.summary.id) {
                Ok(Some(summary)) => selected.summary = summary,
                Ok(None) => {
                    if self.anchor == Some(selected.summary.id) {
                        self.anchor = None;
                    }
                    if self.selection_anchor == Some(selected.summary.id) {
                        self.selection_anchor = None;
                    }
                    if self.checked.remove(&selected.summary.id) {
                        self.mark_selection_dirty();
                    }
                    self.clear_reader();
                },
                Err(error) => self.error = format!("{error:#}"),
            }
        }
        laps.lap("maildir reader");
        if run_slow {
            other_changed |= self.poll_spamsieve().unwrap_or_else(|e| {
                self.spamsieve.error = Some(format!("{e:#}"));
                true
            });
            other_changed |= self.poll_hooks().unwrap_or_else(|e| {
                self.hooks.error = Some(format!("{e:#}"));
                true
            });
            laps.lap("spamsieve+hooks");
            match self.poll_workers() {
                Ok(true) => {
                    sync_changed = true;
                    if self.sync_slice.is_none() {
                        other_changed = true;
                    }
                },
                Ok(false) => {},
                Err(error) => {
                    self.error = format!("{error:#}");
                    other_changed = true;
                },
            }
            laps.lap("workers");
            if self.search_indexer.is_some() {
                mail_changed |= self.poll_search_indexer();
            } else {
                match self.index_pending() {
                    Ok(indexed) => {
                        // Background FTS5 indexing only affects the UI when a search is active.
                        if indexed
                            && (!self.search.trim().is_empty()
                                || self.active_saved_search.is_some())
                        {
                            mail_changed = true;
                        }
                    },
                    Err(error) => {
                        self.error = format!("{error:#}");
                        other_changed = true;
                    },
                }
            }
            laps.lap("indexer");
            match self.mailbox_tick() {
                Ok(counted) => mail_changed |= counted,
                Err(error) => {
                    self.error = format!("{error:#}");
                    other_changed = true;
                },
            }
        }
        laps.lap("mailbox tick");
        // Completed background reads update published state without scheduling the same reads again.
        other_changed |= self.poll_background().unwrap_or_else(|error| {
            self.error = format!("{error:#}");
            true
        });
        other_changed |= self.poll_reader().unwrap_or_else(|error| {
            self.error = format!("{error:#}");
            true
        });
        other_changed |= self.poll_inspection().unwrap_or_else(|error| {
            self.error = format!("{error:#}");
            true
        });
        laps.lap("replies");
        let throttle_interval = std::time::Duration::from_millis(1500);
        let flush_due = self.deferred_mail_refresh
            && self
                .last_calendar_mail_publish
                .is_none_or(|at| at.elapsed() >= throttle_interval);
        if (mail_changed || flush_due || other_changed || calendar_changed || sync_changed)
            && tick_guard.is_none()
        {
            tick_guard = self.arm_watchdog_for_work();
        }
        if mail_changed || flush_due {
            // While the user is viewing the Calendar, throttle background mail
            // sync redraws so GPUI stays responsive for calendar interactions.
            let throttled = self.calendar_slot.is_active()
                && !other_changed
                && self
                    .last_calendar_mail_publish
                    .is_some_and(|at| at.elapsed() < throttle_interval);
            if throttled {
                self.deferred_mail_refresh = true;
            } else {
                self.deferred_mail_refresh = false;
                if self.calendar_slot.is_active() {
                    self.last_calendar_mail_publish = Some(std::time::Instant::now());
                }
                let start = std::time::Instant::now();
                self.related_cache.invalidate();
                self.related_dirty = true;
                let refreshed = self.refresh_in_background();
                crate::perf::ui("tick.refresh", start);
                match refreshed {
                    // The page's arrival publishes; nothing else is new yet.
                    Ok(true) if !other_changed => {},
                    refreshed => {
                        if let Err(error) = refreshed.and_then(|_| self.publish(host)) {
                            host.fail(format!("{error:#}"));
                        }
                    },
                }
            }
        } else if other_changed {
            if let Err(error) = self.publish(host) {
                host.fail(format!("{error:#}"));
            }
        } else if calendar_changed && let Err(error) = self.publish_calendar(host) {
            host.fail(format!("{error:#}"));
        }
        laps.lap("refresh+publish");
        if sync_changed {
            self.push_sync_slice();
        }
        if run_slow {
            if let Err(error) = self.publish_badges(host) {
                host.fail(format!("{error:#}"));
            }
            laps.lap("badges");
            if let Some(event) = self.outside.composer.take() {
                let id = self.outside.composer_id.take();
                if let Err(error) = self.composer_event(host, event, id.as_deref()) {
                    host.fail(error.to_string());
                }
            }
            if let Err(error) = self.refresh_composers(host, maildir_changed) {
                host.fail(error.to_string());
            }
            laps.lap("composers");
        }
        // A tick that changed something logs its laps at debug level too.
        let any_changed = mail_changed || other_changed || calendar_changed;
        if any_changed {
            laps.loud();
        }
        drop(tick_guard);
        self.park_watchdog_if_idle(any_changed || sync_changed);
    }
}

#[cfg(test)]
mod watchdog_tests {
    use {
        super::*,
        crate::diagnostics::{
            Profile,
            watchdog::{HangWatchdog, WatchdogConfig},
        },
        std::time::{Duration, Instant},
    };

    #[test]
    fn provider_disarms_watchdog_when_idle_and_rearms_on_activity() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let logs = dir.path().join("logs");
        let watchdog = HangWatchdog::start(WatchdogConfig::new(logs, Profile::Demo))?;
        let handle = watchdog.handle();

        let mut mail = Mail::new(dir.path().to_owned(), true).with_watchdog(handle.clone());
        mail.initialize()?;
        mail.mark_watchdog_active();
        assert!(handle.is_monitoring());

        // Simulate quiet ticks past the idle grace period.
        mail.last_watchdog_activity = Instant::now().checked_sub(Duration::from_secs(3));
        mail.park_watchdog_if_idle(false);
        assert!(mail.watchdog_idle);
        assert!(!handle.is_monitoring());

        // New activity immediately re-arms the watchdog.
        mail.park_watchdog_if_idle(true);
        assert!(!mail.watchdog_idle);
        assert!(handle.is_monitoring());

        drop(mail);
        drop(watchdog);
        Ok(())
    }
}
