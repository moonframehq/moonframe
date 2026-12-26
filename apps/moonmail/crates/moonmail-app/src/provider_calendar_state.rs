use crate::provider::calendar::*;

impl CalendarState {
    pub(in crate::provider) fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({
            "view": self.view,
            "sync_status": self.remote.status(self.view.as_ref()),
            "writing": self.remote.writing(),
            "catalog": self.remote.catalog,
            "error": self.error,
        })
    }

    pub(in crate::provider) fn publish_if_connected(&self) {
        if let Some(host) = &self.host {
            host.publish_json(&self.snapshot());
        }
    }

    pub(in crate::provider) fn prewarm(&mut self) -> Result<()> {
        match std::fs::read(self.root.join(CALENDAR_LIST)) {
            Ok(bytes) => self.remote.catalog = serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Err(error) => return Err(error.into()),
        }
        match std::fs::read(self.root.join(REMOTE_PREF)) {
            Ok(bytes) => {
                self.remote.saved = Some(serde_json::from_slice(&bytes)?);
                return Ok(());
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Err(error) => return Err(error.into()),
        }
        let pref = self.root.join(FOLDER_PREF);
        let default_dir = self.root.join("Calendars");
        let should_warm = pref.exists()
            || Folder(default_dir)
                .fingerprint()
                .is_ok_and(|fp| !fp.is_empty());
        if should_warm {
            let today = Local::now().date_naive();
            let _ = self
                .local
                .start(self.root.clone(), None, today, Mode::Month);
        }
        Ok(())
    }

    pub(in crate::provider) fn agent_state(&self) -> serde_json::Value {
        let Some(view) = &self.view else {
            return serde_json::Value::Null;
        };
        let events: Vec<&Event> = if view.layout.mode == Mode::Year {
            let cached: &[CachedEvent] = if view.folder.is_some() {
                self.local
                    .cache
                    .as_ref()
                    .map_or(&[], |c| c.events.as_slice())
            } else if let Some(sel) = &view.selected {
                self.remote
                    .cached_events(&view.account, &sel.id)
                    .map_or(&[], |c| c.events.as_slice())
            } else {
                &[]
            };
            let range = display_range(view.layout.anchor, Mode::Year).ok();
            cached
                .iter()
                .filter(|e| range.is_none_or(|r| e.intersects(&r)))
                .take(100)
                .map(|e| &e.event)
                .collect()
        } else {
            view.events.iter().take(100).collect()
        };
        serde_json::json!({
            "mode": view.layout.mode,
            "anchor": view.layout.anchor,
            "title": view.layout.title(),
            "today": view.layout.today(),
            "account": view.account,
            "read_only_folder": view.folder.is_some(),
            "selected": view.selected,
            "calendars": view.calendars,
            "events": events,
        })
    }

    pub(in crate::provider) fn evict_account(
        &mut self,
        email: &str,
        clear_view: bool,
    ) -> Result<()> {
        if clear_view
            && self
                .remote
                .saved
                .as_ref()
                .is_some_and(|s| s.account == email)
        {
            self.remote.remember(&self.root, None)?;
        }
        if clear_view {
            self.remote.update_catalog(&self.root, email, None)?;
        }
        self.remote.evict(email);
        if clear_view
            && self
                .view
                .as_ref()
                .is_some_and(|view| view.folder.is_none() && view.account == email)
        {
            self.view = None;
        }
        Ok(())
    }

    pub(in crate::provider) fn jump(&mut self, msg: &Data) -> Result<bool> {
        let view = self.view.as_ref().context("Open a calendar first")?;
        let action = if view.folder.is_some() {
            Action::CalendarFolder
        } else {
            Action::CalendarLoad
        };
        let anchor = if msg.get("today").and_then(Data::as_bool) == Some(true) {
            Local::now().date_naive().to_string()
        } else {
            msg.get("anchor")
                .and_then(Data::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| view.layout.anchor.to_string())
        };
        let default_mode = match view.layout.mode {
            Mode::Day => "day",
            Mode::Week => "week",
            Mode::Month => "month",
            Mode::Year => "year",
        };
        let refresh = msg.get("refresh").and_then(Data::as_bool).unwrap_or(false);
        let data = Data::map([
            ("anchor", Data::from(anchor)),
            (
                "mode",
                Data::from(
                    msg.get("mode")
                        .and_then(Data::as_str)
                        .unwrap_or(default_mode),
                ),
            ),
            ("account", Data::from(view.account.clone())),
            (
                "calendar",
                Data::from(view.selected.as_ref().map_or("", |c| c.id.as_str())),
            ),
            ("refresh", Data::Bool(refresh)),
        ]);
        self.handle(action, &data)
    }

    /// Returns whether the published snapshot changed and should be pushed to the UI.
    pub(in crate::provider) fn handle(&mut self, action: Action, msg: &Data) -> Result<bool> {
        let text = |key| msg.get(key).and_then(Data::as_str).unwrap_or("");
        let refresh = msg.get("refresh").and_then(Data::as_bool).unwrap_or(false);
        // Drain any completed startup pre-warm before deciding whether we need a new load.
        let mut drained = false;
        if self.local.job.is_some() {
            drained = self.poll_folder()?;
        }
        if action != Action::CalendarConnect {
            self.active = true;
        }
        if action == Action::CalendarOpen {
            if self.view.is_some() || self.remote.job.is_some() || self.local.job.is_some() {
                return Ok(drained);
            }
            if let Some(source) = &self.remote.saved {
                let data = Data::map([
                    ("account", Data::from(source.account.clone())),
                    ("calendar", Data::from(source.calendar.clone())),
                ]);
                return self.handle(Action::CalendarLoad, &data);
            }
        }
        ensure!(!self.remote.writing(), "Calendar operation in progress");
        let anchor = if text("anchor").is_empty() {
            Local::now().date_naive()
        } else {
            text("anchor").parse::<NaiveDate>()?
        };
        let mode = Mode::parse(text("mode"))?;
        layout::window(anchor, mode)?;
        if matches!(
            action,
            Action::CalendarFolder | Action::CalendarOpen | Action::CalendarAttach
        ) {
            let path = if action == Action::CalendarAttach {
                let Some(Data::List(paths)) = msg.get("paths") else {
                    bail!("Choose a calendar folder")
                };
                ensure!(paths.len() == 1, "Choose one calendar folder");
                Some(PathBuf::from(
                    paths[0].as_str().context("Invalid calendar path")?,
                ))
            } else {
                None
            };

            // Cancel any pending remote calendar fetch when switching to a local folder.
            self.remote.generation = self.remote.generation.wrapping_add(1);
            self.remote.job = None;
            if path.is_none() && !refresh {
                let target = self
                    .view
                    .as_ref()
                    .and_then(|v| v.folder.clone())
                    .or_else(|| resolve_saved_folder(&self.root).ok());
                if let Some(target) = target
                    && let Ok(fp) = Folder(target.clone()).fingerprint()
                {
                    if let Some(cache) = &self.local.cache
                        && cache.path == target
                        && cache.fingerprint == fp
                    {
                        let view = build_view(
                            "",
                            vec![cache.calendar.clone()],
                            Some(cache.calendar.clone()),
                            Some(cache.path.clone()),
                            anchor,
                            mode,
                            &cache.events,
                        )?;
                        self.view = Some(view);
                        self.remote.remember(&self.root, None)?;
                        self.local.checked = Some(Instant::now());
                        self.local.generation = self.local.generation.wrapping_add(1);
                        self.local.job = None;
                        return Ok(true);
                    }
                    if fp.is_empty() {
                        let calendar = folder_calendar(&target);
                        let cached = CachedFolder {
                            path: target.clone(),
                            fingerprint: fp,
                            calendar: calendar.clone(),
                            events: Vec::new(),
                        };
                        let view = build_view(
                            "",
                            vec![calendar.clone()],
                            Some(calendar),
                            Some(target),
                            anchor,
                            mode,
                            &cached.events,
                        )?;
                        self.local.cache = Some(cached);
                        self.view = Some(view);
                        self.remote.remember(&self.root, None)?;
                        self.local.checked = Some(Instant::now());
                        self.local.generation = self.local.generation.wrapping_add(1);
                        self.local.job = None;
                        return Ok(true);
                    }
                }
            }
            self.local.start(self.root.clone(), path, anchor, mode)?;
            return Ok(drained);
        }
        ensure!(
            !self.disconnecting.contains(text("account")),
            "Account is disconnecting"
        );
        let account = Account::load_for(&self.root, text("account"))?
            .context("Choose a connected calendar account")?;
        ensure!(!account.offline, "This account is offline");
        let id = text("calendar").to_owned();
        // A late folder read must never replace a newly selected remote calendar.
        self.local.job = None;
        let is_read_only = action == Action::CalendarLoad;
        if is_read_only && !refresh {
            let range = display_range(anchor, mode)?;
            if let Some((calendars, selected)) = self.remote.resolve(&account.email, &id) {
                let cached_range = self.remote.cached_events(&account.email, &selected.id);
                let covered = cached_range.is_some_and(|entry| entry.covers(&range));
                let cached_events: &[CachedEvent] =
                    cached_range.map_or(&[], |entry| entry.events.as_slice());
                let view = build_view(
                    &account.email,
                    calendars.clone(),
                    Some(selected.clone()),
                    None,
                    anchor,
                    mode,
                    cached_events,
                )?;
                self.remote.remember(
                    &self.root,
                    Some(RemoteSelection {
                        account: account.email.clone(),
                        calendar: selected.id.clone(),
                    }),
                )?;
                self.view = Some(view);
                self.remote.job = None;
                if covered {
                    // Full cache hit: render immediately without network or Keychain I/O.
                    return Ok(true);
                }
                // Optimistically switched view immediately; fetch missing range in background
                // without repeating account verification or calendar discovery.
                self.start_remote_fetch(
                    account,
                    selected.id.clone(),
                    anchor,
                    mode,
                    Operation::Load,
                    Some((calendars, selected)),
                )?;
                return Ok(true);
            }
        }
        if is_read_only {
            self.start_remote_fetch(account, id, anchor, mode, Operation::Load, None)?;
            return Ok(true);
        }
        let op = match action {
            Action::CalendarInvite | Action::CalendarAccept => {
                let view = self
                    .view
                    .as_ref()
                    .filter(|v| {
                        v.account == account.email
                            && v.selected.as_ref().is_some_and(|c| c.id == id)
                            && v.layout.anchor == anchor
                            && v.layout.mode == mode
                    })
                    .context("Refresh the calendar first")?;
                let access = account
                    .write_access()
                    .context("This account is read-only; calendars are not changed")?;
                if action == Action::CalendarAccept {
                    Operation::Accept(
                        access,
                        view.events
                            .iter()
                            .find(|e| e.id == text("event") && e.etag == text("etag") && e.pending)
                            .context("Refresh this invitation")?
                            .clone(),
                    )
                } else {
                    let parse = |s: &str| {
                        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M")
                            .map(|d| d.and_utc())
                            .context("Use YYYY-MM-DD HH:MM in UTC")
                    };
                    ensure!(
                        view.invitation_id == text("invitation_id"),
                        "Reopen the invitation form"
                    );
                    Operation::Invite(
                        access,
                        Invitation::new(
                            uuid::Uuid::parse_str(&view.invitation_id)?,
                            text("title"),
                            text("guest"),
                            parse(text("start"))?,
                            parse(text("end"))?,
                        )?,
                    )
                }
            },
            Action::CalendarConnect => Operation::Connect(text("endpoint").to_owned()),
            _ => bail!("Unknown calendar operation"),
        };
        self.start_remote_fetch(account, id, anchor, mode, op, None)?;
        Ok(true)
    }

    fn start_remote_fetch(
        &mut self,
        account: Account,
        id: String,
        anchor: NaiveDate,
        mode: Mode,
        op: Operation,
        known: Option<(Vec<Calendar>, Calendar)>,
    ) -> Result<()> {
        if self.demo {
            bail!("Demo mode is offline. Launch `just run` to connect an account.");
        }
        let generation = self.remote.generation.wrapping_add(1);
        let (tx, rx) = mpsc::channel();
        let writing = !matches!(op, Operation::Load);
        ensure!(
            !self.disconnecting.contains(&account.email),
            "Account is disconnecting"
        );
        let job_account = account.email.clone();
        #[cfg(test)]
        let fixture = self.remote.fixture.clone();
        std::thread::Builder::new()
            .name("calendar-remote".into())
            .spawn(move || {
                let result = fetch_remote(
                    &account,
                    &id,
                    anchor,
                    mode,
                    op,
                    known,
                    #[cfg(test)]
                    fixture,
                );
                let _ = tx.send(RemoteJobResult { generation, result });
            })?;
        self.remote.generation = generation;
        self.remote.checked = Some(Instant::now());
        self.remote.job = Some(RemoteJob {
            account: job_account,
            writing,
            receiver: rx,
        });
        Ok(())
    }

    pub(in crate::provider) fn poll_remote(&mut self) -> Result<bool> {
        let Some(job) = &self.remote.job else {
            if self.active
                && self
                    .remote
                    .checked
                    .is_some_and(|t| t.elapsed() >= REFRESH_INTERVAL)
                && self.local.job.is_none()
                && self.view.as_ref().is_none_or(|v| v.folder.is_none())
                && let Some(source) = &self.remote.saved
            {
                self.remote.checked = Some(Instant::now());
                if let Some(account) = Account::load_for(&self.root, &source.account)?
                    && !account.offline
                {
                    let (anchor, mode) = self.view.as_ref().map_or_else(
                        || (Local::now().date_naive(), Mode::Month),
                        |v| (v.layout.anchor, v.layout.mode),
                    );
                    self.start_remote_fetch(
                        account,
                        source.calendar.clone(),
                        anchor,
                        mode,
                        Operation::Load,
                        None,
                    )?;
                    return Ok(true);
                }
            }
            return Ok(false);
        };
        let received = match job.receiver.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return Ok(false),
            Err(e) => {
                self.remote.job = None;
                return Err(e.into());
            },
        };
        let writing = job.writing;
        self.remote.job = None;
        self.remote.checked = Some(Instant::now());
        if received.generation != self.remote.generation {
            return Ok(true);
        }
        let (mut view, update) = received.result.inspect_err(|e| {
            self.remote.last_error = Some(format!("{e:#}"));
        })?;
        let recovered = self
            .remote
            .last_error
            .take()
            .is_some_and(|e| self.error == e);
        if recovered {
            self.error.clear();
        }
        self.remote.remember(
            &self.root,
            Some(RemoteSelection {
                account: view.account.clone(),
                calendar: update.calendar_id.clone().unwrap_or_default(),
            }),
        )?;
        self.remote
            .update_catalog(&self.root, &update.account, Some(&update.calendars))?;
        self.remote.record(update);
        if !writing
            && let Some(current) = &self.view
            && current.account == view.account
            && current.selected == view.selected
            && current.layout.anchor == view.layout.anchor
            && current.layout.mode == view.layout.mode
        {
            if current.calendars == view.calendars
                && current.events == view.events
                && current.layout == view.layout
            {
                return Ok(true);
            }
            view.invitation_id.clone_from(&current.invitation_id);
        }
        self.view = Some(view);
        Ok(true)
    }

    pub(in crate::provider) fn poll_folder(&mut self) -> Result<bool> {
        if let Some(job) = &self.local.job {
            let received = match job.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(e) => {
                    self.local.job = None;
                    return Err(e.into());
                },
            };
            self.local.job = None;
            if received.generation != self.local.generation {
                return Ok(false);
            }
            let cached = received.result.inspect_err(|error| {
                self.local.last_error = Some(format!("{error:#}"));
            })?;
            let view = build_view(
                "",
                vec![cached.calendar.clone()],
                Some(cached.calendar.clone()),
                Some(cached.path.clone()),
                received.anchor,
                received.mode,
                &cached.events,
            )?;
            if received.picked {
                let mut tmp = tempfile::NamedTempFile::new_in(&self.root)?;
                serde_json::to_writer(&mut tmp, &cached.path)?;
                tmp.persist(self.root.join(FOLDER_PREF))?;
            }
            self.remote.remember(&self.root, None)?;
            self.local.cache = Some(cached);
            let recovered = self
                .local
                .last_error
                .take()
                .is_some_and(|error| self.error == error);
            if recovered {
                self.error.clear();
            }
            if self.view.as_ref().is_some_and(|old| {
                old.folder == view.folder && old.layout == view.layout && old.events == view.events
            }) {
                return Ok(recovered);
            }
            self.view = Some(view);
            return Ok(true);
        }
        if self.active
            && self.remote.job.is_none()
            && self
                .local
                .checked
                .is_some_and(|t| t.elapsed() >= REFRESH_INTERVAL)
            && let Some(view) = self.view.as_ref().filter(|v| v.folder.is_some())
        {
            // Cheap stat check first: skip background parsing if no .ics file changed.
            let unchanged = view.folder.as_ref().is_some_and(|path| {
                self.local.cache.as_ref().is_some_and(|cache| {
                    cache.path == *path
                        && Folder(path.clone())
                            .fingerprint()
                            .is_ok_and(|fp| fp == cache.fingerprint)
                })
            });
            if unchanged {
                self.local.checked = Some(Instant::now());
            } else {
                self.local.start(
                    self.root.clone(),
                    None,
                    view.layout.anchor,
                    view.layout.mode,
                )?;
            }
        }
        Ok(false)
    }
}
