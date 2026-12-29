//! The steps of a tick: what the workers finished is taken in, and what it
//! changed is published. [`Mail::tick`] says their order.

use crate::provider::*;

/// Mail found while the calendar shows is published this often at most.
const CALENDAR_THROTTLE: std::time::Duration = std::time::Duration::from_millis(1500);
/// How often a tick looks for changes that no worker tells it of.
const SLOW_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// What a tick found changed, so that only what shows it is published.
#[derive(Clone, Copy, Default)]
pub(super) struct Changed {
    /// Messages, so the list is read again.
    pub(super) mail: bool,
    pub(super) calendar: bool,
    /// Something else the whole snapshot shows.
    pub(super) other: bool,
    /// Only how syncing goes.
    pub(super) sync: bool,
    /// Mail another program may have changed, so open messages are stale.
    pub(super) outside: bool,
}

impl Changed {
    /// Whether more than how syncing goes changed.
    pub(super) fn shown(self) -> bool {
        self.mail || self.other || self.calendar
    }

    /// New mail came from outside the app.
    fn arrived(&mut self) {
        self.mail = true;
        self.outside = true;
        self.sync = true;
    }
}

/// Tells the app of a failure to publish.
fn told(host: &Handle, published: Result<()>) {
    if let Err(error) = published {
        host.fail(format!("{error:#}"));
    }
}

impl Mail {
    /// Whether a step changed something; its error is something to show.
    fn noted(&mut self, step: Result<bool>) -> bool {
        step.unwrap_or_else(|error| {
            self.error = format!("{error:#}");
            true
        })
    }

    /// A change in how syncing goes, which shows elsewhere than in its own
    /// slice only when there is none.
    fn sync_moved(&self, changed: &mut Changed) {
        changed.sync = true;
        changed.other |= self.sync_slice.is_none();
    }

    /// Whether this tick also takes the slow steps.
    pub(super) fn slow_steps_due(&mut self, changed: Changed) -> bool {
        let due = changed.mail
            || self
                .last_slow_tick
                .is_none_or(|at| at.elapsed() >= SLOW_EVERY);
        if due {
            self.last_slow_tick = Some(std::time::Instant::now());
        }
        due
    }

    pub(super) fn take_loaded(&mut self, changed: &mut Changed, laps: &mut crate::perf::Laps) {
        let images = self.poll_images();
        changed.other |= self.noted(images);
        let bodies = self.poll_body_fetch();
        changed.other |= self.noted(bodies);
        laps.lap("images");
        let folder = self.poll_calendar_folder();
        changed.calendar |= self.noted(folder);
        let remote = self.poll_calendar_remote();
        changed.calendar |= self.noted(remote);
        laps.lap("calendar");
        changed.other |= self.poll_unsubscribe();
        changed.other |= self.meeting_brief.poll_brief();
        let subs_done = (|| -> Result<bool> {
            let mut sub_changed = false;
            if self.subscriptions.is_running() {
                let mut writable = Archive::open(&self.root)?;
                sub_changed |= self.subscriptions.poll_one_click(&mut writable)?;
            }
            if let Some(archive) = self.archive.as_ref() {
                sub_changed |= self.subscriptions.poll_backfill(
                    archive,
                    &self.root,
                    self.writer_handle.as_ref(),
                    &self.wake,
                )?;
            }
            Ok(sub_changed)
        })();
        changed.other |= self.noted(subs_done);
        let security = self.poll_security();
        changed.other |= self.noted(security);
        laps.lap("unsubscribe+security");
    }

    /// The provider found for an address being added.
    pub(super) fn take_discovery(&mut self, changed: &mut Changed) {
        let Some(receiver) = &self.discovery_job else {
            return;
        };
        match receiver.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Ok(Ok(discovery)) => self.discovery = Some(discovery),
            Ok(Err(error)) => self.discovery_error = error,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.discovery_error =
                    "Provider lookup stopped. Choose from the list or try again.".into();
            },
        }
        self.discovery_job = None;
        changed.other = true;
    }

    /// What the network operation the user started says.
    pub(super) fn take_job(&mut self, changed: &mut Changed) {
        let mut done = false;
        while let Some(receiver) = &self.job {
            let event = match receiver.try_recv() {
                Ok(event) => event,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if !done {
                        self.error =
                            "Network worker stopped unexpectedly; use Sync to retry".into();
                        changed.other = true;
                        done = true;
                    }
                    break;
                },
            };
            match event {
                Event::Progress(status) => {
                    self.status = status;
                    self.sync_moved(changed);
                },
                Event::CertificateRefused => {
                    self.certificates.refused();
                    changed.other = true;
                },
                Event::Certificates(email, found) => {
                    self.certificates.found(email, found);
                    changed.other = true;
                },
                Event::Done(result) => {
                    done = true;
                    changed.mail = true;
                    self.job_done(result);
                },
            }
        }
        if !done {
            return;
        }
        self.job = None;
        changed.sync = true;
        if let Err(error) = self.configure_workers().and_then(|()| self.start_maildir()) {
            self.error = format!("{error:#}");
            changed.other = true;
        }
    }

    fn job_done(&mut self, result: std::result::Result<(), String>) {
        let Err(error) = result else {
            self.status = "Operation completed".into();
            return;
        };
        // The UI error chain can contain private server response text.
        tracing::warn!("operation stopped");
        self.status = "Operation stopped".into();
        self.error = error;
    }

    pub(super) fn take_maildir(&mut self, changed: &mut Changed) {
        let Some(worker) = &self.maildir else {
            return;
        };
        for event in worker.events.try_iter() {
            changed.arrived();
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

    pub(super) fn take_msgvault(&mut self, changed: &mut Changed) {
        let Some(worker) = &self.msgvault else {
            return;
        };
        for event in worker.events.try_iter() {
            match event {
                crate::msgvault::Event::Progress(status) => {
                    self.status = status;
                    self.sync_moved(changed);
                },
                crate::msgvault::Event::Updated => {
                    changed.arrived();
                    self.prepared_search = None;
                    if self.status == "Retrying msgvault" {
                        self.error.clear();
                    }
                    self.status = "msgvault mirrored".into();
                },
                crate::msgvault::Event::Failed(error) => {
                    changed.arrived();
                    self.prepared_search = None;
                    self.status = "Retrying msgvault".into();
                    self.error = error;
                },
            }
        }
    }

    /// Mail changed by another process, as a command an agent ran.
    pub(super) fn take_outside(&mut self, changed: &mut Changed) {
        match self.outside_changes() {
            Ok(outside) => {
                changed.mail |= outside;
                changed.outside |= outside;
            },
            Err(error) => {
                self.error = format!("{error:#}");
                changed.other = true;
            },
        }
    }

    /// Reads the open message again, or closes it if it is gone.
    pub(super) fn follow_selected(&mut self) {
        self.reader_cache.invalidate_all();
        self.wake_background_workers();
        let Some(selected) = &mut self.selected else {
            return;
        };
        let Some(archive) = &self.archive else {
            return;
        };
        let id = selected.summary.id;
        match archive.live_summary(id) {
            Ok(Some(summary)) => selected.summary = summary,
            Ok(None) => {
                self.anchor.take_if(|anchor| *anchor == id);
                self.selection_anchor.take_if(|anchor| *anchor == id);
                if self.checked.remove(&id) {
                    self.mark_selection_dirty();
                }
                self.clear_reader();
            },
            Err(error) => self.error = format!("{error:#}"),
        }
    }

    /// The steps that need not be taken on every tick.
    pub(super) fn take_slow(&mut self, changed: &mut Changed, laps: &mut crate::perf::Laps) {
        changed.other |= self.poll_spamsieve().unwrap_or_else(|e| {
            self.spamsieve.error = Some(format!("{e:#}"));
            true
        });
        changed.other |= self.poll_hooks().unwrap_or_else(|e| {
            self.hooks.error = Some(format!("{e:#}"));
            true
        });
        laps.lap("spamsieve+hooks");
        match self.poll_workers() {
            Ok(true) => self.sync_moved(changed),
            Ok(false) => {},
            Err(error) => {
                self.error = format!("{error:#}");
                changed.other = true;
            },
        }
        laps.lap("workers");
        self.take_index(changed);
        laps.lap("indexer");
        match self.mailbox_tick() {
            Ok(counted) => changed.mail |= counted,
            Err(error) => {
                self.error = format!("{error:#}");
                changed.other = true;
            },
        }
    }

    fn take_index(&mut self, changed: &mut Changed) {
        if self.search_indexer.is_some() {
            changed.mail |= self.poll_search_indexer();
            return;
        }
        match self.index_pending() {
            // Background FTS5 indexing only affects the UI when a search is active.
            Ok(indexed) => {
                changed.mail |= indexed
                    && (!self.search.trim().is_empty() || self.active_saved_search.is_some());
            },
            Err(error) => {
                self.error = format!("{error:#}");
                changed.other = true;
            },
        }
    }

    /// Completed background reads update published state without scheduling
    /// the same reads again.
    pub(super) fn take_replies(&mut self, changed: &mut Changed) {
        let background = self.poll_background();
        changed.other |= self.noted(background);
        let reader = self.poll_reader();
        changed.other |= self.noted(reader);
        let inspection = self.poll_inspection();
        changed.other |= self.noted(inspection);
    }

    /// Whether mail held back while the calendar showed is due.
    pub(super) fn held_mail_due(&self) -> bool {
        self.deferred_mail_refresh
            && self
                .last_calendar_mail_publish
                .is_none_or(|at| at.elapsed() >= CALENDAR_THROTTLE)
    }

    pub(super) fn publish_changes(&mut self, host: &Handle, changed: Changed, held_due: bool) {
        if changed.mail || held_due {
            return self.publish_mail(host, changed);
        }
        if changed.other {
            return told(host, self.publish(host));
        }
        if changed.calendar {
            told(host, self.publish_calendar(host));
        }
    }

    fn publish_mail(&mut self, host: &Handle, changed: Changed) {
        // While the user is viewing the Calendar, throttle background mail
        // sync redraws so GPUI stays responsive for calendar interactions.
        self.deferred_mail_refresh = self.calendar_slot.is_active()
            && !changed.other
            && self
                .last_calendar_mail_publish
                .is_some_and(|at| at.elapsed() < CALENDAR_THROTTLE);
        if self.deferred_mail_refresh {
            return;
        }
        if self.calendar_slot.is_active() {
            self.last_calendar_mail_publish = Some(std::time::Instant::now());
        }
        if self.reply_zero.loaded
            && let Some(archive) = self.archive.as_mut()
        {
            let selected = self.selected.as_ref().map(|d| d.summary.id);
            if let Err(error) = archive
                .reply_zero_sync_dirty()
                .map_err(anyhow::Error::from)
                .and_then(|_| self.reply_zero.refresh(archive, selected))
            {
                self.error = format!("{error:#}");
            }
        }
        let start = std::time::Instant::now();
        self.related_cache.invalidate();
        self.related_dirty = true;
        let refreshed = self.refresh_in_background();
        crate::perf::ui("tick.refresh", start);
        // The page's arrival publishes; nothing else is new yet.
        if matches!(refreshed, Ok(true)) && !changed.other {
            return;
        }
        told(host, refreshed.and_then(|_| self.publish(host)));
    }

    /// Publishes the Dock badge and what draft windows show.
    pub(super) fn publish_windows(
        &mut self,
        host: &Handle,
        changed: Changed,
        laps: &mut crate::perf::Laps,
    ) {
        told(host, self.publish_badges(host));
        laps.lap("badges");
        if let Some(event) = self.outside.composer.take() {
            let id = self.outside.composer_id.take();
            if let Err(error) = self.composer_event(host, event, id.as_deref()) {
                host.fail(error.to_string());
            }
        }
        if let Err(error) = self.refresh_composers(host, changed.outside) {
            host.fail(error.to_string());
        }
        laps.lap("composers");
    }
}
