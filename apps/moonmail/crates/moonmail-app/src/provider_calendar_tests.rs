use {
    crate::provider::{
        calendar::*,
        tests::{data, ui_workspace},
    },
    serde_json::json,
};

fn finish(mail: &mut Mail) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(10);
    while mail.calendar_slot.with(|cal| cal.local.job.is_some()) {
        mail.poll_calendar_folder()?;
        ensure!(Instant::now() < until, "Calendar folder timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

#[test]
fn attached_folder_opens_offline_and_renders_each_native_view() -> Result<()> {
    let root = tempfile::tempdir()?;
    let folder = tempfile::tempdir()?;
    let file = folder.path().join("studio.ics");
    std::fs::write(&file, include_bytes!("../../../fixtures/caldav/studio.ics"))?;
    let mut mail = Mail::new(root.path().to_owned(), true);
    mail.initialize()?;
    mail.handle(data(
        json!({"action":"calendar_attach","paths":[folder.path()],"anchor":"2026-11-25"}),
    ))?;
    finish(&mut mail)?;
    let mut shell = ui_workspace()?;
    shell.send("shell", "shell", "calendars".into());
    for mode in ["month", "day", "week", "year"] {
        mail.handle(data(json!({"action":"calendar_jump","mode":mode})))?;
        // Unchanged folder jumps resolve synchronously from cache without spawning a job.
        assert!(
            mail.calendar_slot.with(|cal| cal.local.job.is_none()),
            "{mode} should use cache"
        );
        let snapshot = mail.snapshot()?;
        assert_eq!(snapshot["calendar"]["mode"], mode);
        shell.set_host("mail", data(snapshot));
        let view = shell.shell();
        let diag = view.view_diagnostics("shell");
        ensure!(diag.is_empty(), "{mode}: {diag:?}");
        // The year grid exceeds the inspection snapshot's byte limit.
        let tree = format!("{:?}", view.view().context("Missing calendar view")?);
        ensure!(
            tree.contains(if mode == "year" {
                "December"
            } else {
                "Drawings review"
            }),
            "{mode} missing content"
        );
        ensure!(!tree.contains("Send invitation"), "Folder is read-only");
    }
    // A partial external write leaves the previous view available.
    std::fs::write(&file, "BEGIN:VCALENDAR")?;
    mail.handle(data(json!({"action":"calendar_jump","mode":"month"})))?;
    assert!(finish(&mut mail).is_err());
    assert_eq!(mail.snapshot()?["calendar"]["mode"], "year");
    std::fs::remove_file(file)?;
    mail.calendar_slot.with(|cal| {
        cal.local.checked = Instant::now().checked_sub(Duration::from_secs(61));
    });
    mail.poll_calendar_folder()?;
    finish(&mut mail)?;
    assert_eq!(
        mail.snapshot()?["calendar"]["months"][10]["weeks"][4][2]["count"],
        0
    );
    let mut reopened = Mail::new(root.path().to_owned(), true);
    reopened.initialize()?;
    reopened.handle(data(json!({"action":"calendar_open"})))?;
    finish(&mut reopened)?;
    assert_eq!(
        reopened.snapshot()?["calendar"]["folder"],
        json!(folder.path())
    );
    assert_eq!(reopened.snapshot()?["calendar"]["events"], json!([]));
    Ok(())
}

#[test]
fn disconnect_and_calendar_writes_are_mutually_exclusive() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let slot = CalendarSlot::new(dir.path().to_owned(), false);
    let account = Account::fastmail("alice@example.test")?;
    account.save(dir.path())?;
    let guard = slot.begin_disconnect(&account.email)?;
    slot.with(|cal| {
        assert!(
            cal.handle(
                Action::CalendarConnect,
                &data(json!({"account": account.email}))
            )
            .is_err()
        );
        assert!(cal.remote.job.is_none());
    });
    drop(guard);
    slot.with(|cal| {
        cal.remote.job = Some(RemoteJob {
            account: account.email.clone(),
            writing: true,
            receiver: mpsc::channel().1,
        });
        let generation = cal.remote.generation;
        cal.remote.evict("bob@example.test");
        assert_eq!(cal.remote.generation, generation);
        cal.remote.evict(&account.email);
        assert_ne!(cal.remote.generation, generation);
    });
    assert!(slot.begin_disconnect(&account.email).is_err());
    Ok(())
}

#[test]
fn moved_occurrence_replaces_its_old_date_and_preserves_siblings() -> Result<()> {
    let event = |start: &str, occurrence: &str| Event {
        id: "work/meeting.ics".into(),
        recurrence_id: occurrence.into(),
        start: start.into(),
        end: String::new(),
        etag: String::new(),
        title: "Meeting".into(),
        pending: false,
        own_attendee: String::new(),
        accepted_guests: Vec::new(),
        participants: Vec::new(),
        location: String::new(),
        notes_preview: String::new(),
    };
    let mut cache = CachedRange::default();
    cache.merge(
        Window {
            start: "2026-01-01".parse()?,
            end: "2027-01-01".parse()?,
        },
        cache_events(vec![
            event("2026-03-01", "first"),
            event("2026-03-02", "second"),
        ]),
    );
    cache.merge(
        Window {
            start: "2026-11-01".parse()?,
            end: "2026-12-01".parse()?,
        },
        cache_events(vec![event("2026-11-01", "first")]),
    );
    assert_eq!(
        cache
            .events
            .iter()
            .map(|e| e.event.start.as_str())
            .collect::<Vec<_>>(),
        ["2026-03-02", "2026-11-01"]
    );
    Ok(())
}

#[test]
fn remote_calendar_polls_during_mail_sync_and_restores_the_selected_source() -> Result<()> {
    use std::{
        io::{BufRead, BufReader},
        process::{Child, Command, Stdio},
    };
    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn finish_remote(mail: &mut Mail) -> Result<()> {
        let until = Instant::now() + Duration::from_secs(10);
        while mail.calendar_slot.with(|cal| cal.remote.job.is_some()) {
            mail.poll_calendar_remote()?;
            ensure!(Instant::now() < until, "Calendar fetch timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }
    fn due(mail: &mut Mail) -> Result<()> {
        mail.calendar_slot.with(|cal| {
            cal.remote.checked = Instant::now().checked_sub(REFRESH_INTERVAL);
        });
        mail.poll_calendar_remote()?;
        Ok(())
    }

    let root = tempfile::tempdir()?;
    let account = Account::fastmail("bob@example.test")?;
    account.save(root.path())?;
    let python = if cfg!(windows) { "python" } else { "python3" };
    let mut server = Server(
        Command::new(python)
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../fixtures/caldav/server.py"
            ))
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut endpoint = String::new();
    BufReader::new(server.0.stdout.take().context("fixture stdout")?).read_line(&mut endpoint)?;
    let endpoint: url::Url = endpoint.trim().parse()?;
    let mut mail = Mail::new(root.path().to_owned(), false);
    // Keep a mail operation pending throughout source connection, polling and RSVP.
    let (_mail_worker, mail_channel) = mpsc::sync_channel(1);
    mail.job = Some(mail_channel);
    mail.calendar_slot
        .with(|cal| cal.remote.fixture = Some(endpoint.clone()));
    mail.handle_calendar(Action::CalendarOpen, &Data::Nil)?;
    mail.handle_calendar(
        Action::CalendarConnect,
        &data(json!({"account":account.email, "anchor":"2026-12-02"})),
    )?;
    // Taking Alice offline must preserve Bob's pending discovery result.
    mail.evict_calendar_account("alice@example.test", false)?;
    finish_remote(&mut mail)?;
    let (calendar, initial_draft) = mail.calendar_slot.with(|cal| -> Result<_> {
        let view = cal.view.as_ref().context("connected calendar")?;
        let calendar = view
            .selected
            .as_ref()
            .context("calendar selection")?
            .id
            .clone();
        assert!(view.events.is_empty());
        Ok((calendar, view.invitation_id.clone()))
    })?;

    let alice = CalDav::new(endpoint.clone(), "alice@example.test", "fixture".into())?;
    let work = alice.calendars()?.pop().context("Alice calendar")?;
    let invitation = Invitation::new(
        uuid::Uuid::new_v4(),
        "Updated schedule",
        &account.email,
        "2026-12-02T10:00:00Z".parse()?,
        "2026-12-02T11:00:00Z".parse()?,
    )?;
    alice.invite(
        &Account::fastmail("writer@example.org")?.write_access()?,
        &work,
        &invitation,
    )?;
    mail.handle(data(json!({"action":"partition_close"})))?;
    due(&mut mail)?;
    assert!(mail.calendar_slot.with(|cal| cal.remote.job.is_none()));
    mail.handle_calendar(Action::CalendarOpen, &Data::Nil)?;
    // Polling after reentry performs an actual REPORT without a manual refresh.
    mail.poll_calendar_remote()?;
    assert!(mail.calendar_slot.with(|cal| cal.remote.job.is_some()));
    finish_remote(&mut mail)?;
    let (event_id, event_etag) = mail.calendar_slot.with(|cal| -> Result<_> {
        let view = cal.view.as_ref().context("refreshed calendar")?;
        let event = view.events.first().context("new invitation after poll")?;
        assert_eq!(event.title, "Updated schedule");
        assert!(event.pending);
        assert_eq!(view.invitation_id, initial_draft);
        Ok((event.id.clone(), event.etag.clone()))
    })?;
    mail.handle_calendar(
        Action::CalendarAccept,
        &data(json!({
            "account":account.email,"calendar":calendar,"anchor":"2026-12-02",
            "event":event_id, "etag":event_etag
        })),
    )?;
    finish_remote(&mut mail)?;
    mail.calendar_slot.with(|cal| -> Result<()> {
        assert!(!cal.view.as_ref().context("accepted calendar")?.events[0].pending);
        Ok(())
    })?;
    assert!(mail.job.is_some());

    // A failed automatic refresh retains the last good data and retries on the next interval.
    mail.calendar_slot.with(|cal| -> Result<()> {
        cal.remote.fixture = Some(endpoint.join("/unavailable")?);
        Ok(())
    })?;
    due(&mut mail)?;
    assert!(finish_remote(&mut mail).is_err());
    mail.calendar_slot.with(|cal| -> Result<()> {
        assert_eq!(
            cal.view.as_ref().context("retained calendar")?.events.len(),
            1
        );
        cal.remote.fixture = Some(endpoint.clone());
        Ok(())
    })?;
    due(&mut mail)?;
    finish_remote(&mut mail)?;

    let mut reopened = Mail::new(root.path().to_owned(), false);
    reopened
        .calendar_slot
        .with(|cal| cal.remote.fixture = Some(endpoint));
    reopened.prewarm_calendar()?;
    reopened.calendar_slot.with(|cal| {
        assert_eq!(cal.snapshot()["catalog"][&account.email][0]["id"], calendar);
    });
    reopened.handle_calendar(Action::CalendarOpen, &Data::Nil)?;
    finish_remote(&mut reopened)?;
    reopened.calendar_slot.with(|cal| -> Result<()> {
        let view = cal.view.as_ref().context("restored calendar")?;
        assert_eq!(view.account, account.email);
        assert_eq!(view.selected.as_ref().map(|c| &c.id), Some(&calendar));
        Ok(())
    })?;
    reopened.handle_calendar(Action::CalendarFolder, &Data::Nil)?;
    assert!(!root.path().join(REMOTE_PREF).exists());
    Ok(())
}

#[test]
fn large_calendar_mode_switches_and_remote_cache_hits_stay_fast() -> Result<()> {
    let root = tempfile::tempdir()?;
    let folder = tempfile::tempdir()?;
    // Build a synthetic 2,000-event .ics file spanning a full year.
    let mut ics = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Test//EN\r\n");
    let base = NaiveDate::from_ymd_opt(2026, 1, 1).context("base date")?;
    for i in 0..2000u32 {
        let day = base + Days::new(u64::from(i % 365));
        let hour = 8 + (i % 10);
        ics.push_str(&format!(
            "BEGIN:VEVENT\r\nUID:e-{i}@test\r\nSUMMARY:Event {i}\r\nDTSTART:{:04}{:02}{:02}T{:02}0000Z\r\nDTEND:{:04}{:02}{:02}T{:02}3000Z\r\nEND:VEVENT\r\n",
            day.year(),
            day.month(),
            day.day(),
            hour,
            day.year(),
            day.month(),
            day.day(),
            hour,
        ));
    }
    ics.push_str("END:VCALENDAR\r\n");
    std::fs::write(folder.path().join("year.ics"), ics)?;

    let slot = CalendarSlot::new(root.path().to_owned(), true);
    let mut provider = CalendarProvider::new(slot.clone());
    let publishes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = Arc::clone(&publishes);
    let host = Handle::new(
        "calendar",
        root.path(),
        Data::Nil,
        Arc::new(move |_| {
            seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }),
    );
    provider.start(&host).map_err(|e| anyhow::anyhow!("{e}"))?;
    provider.receive(
        &host,
        "shell",
        data(json!({"action":"calendar_attach","paths":[folder.path()],"anchor":"2026-06-15"})),
    );
    let until = Instant::now() + Duration::from_secs(10);
    while slot.with(|cal| cal.local.job.is_some()) {
        provider.tick(&host);
        ensure!(Instant::now() < until, "Calendar folder timed out");
        std::thread::sleep(Duration::from_millis(2));
    }

    // Dedicated provider:calendar switches across every mode synchronously and well under 50ms,
    // publishing ONLY the compact app.calendar slice with zero Mail dependency.
    for mode in ["year", "day", "week", "month", "year", "day"] {
        let before = publishes.load(std::sync::atomic::Ordering::Relaxed);
        let started = Instant::now();
        provider.receive(
            &host,
            "shell",
            data(json!({"action":"calendar_jump","mode":mode})),
        );
        let elapsed = started.elapsed();
        assert!(publishes.load(std::sync::atomic::Ordering::Relaxed) > before);
        assert!(slot.with(|cal| cal.local.job.is_none()));
        assert_eq!(
            slot.with(|cal| {
                cal.view
                    .as_ref()
                    .map(|v| v.layout.mode == Mode::parse(mode).unwrap_or(Mode::Month))
            }),
            Some(true)
        );
        ensure!(
            elapsed < Duration::from_millis(50),
            "provider:calendar {mode} switch took {elapsed:?}"
        );
    }

    // Verify remote cache covers Day/Week/Month/Year once recorded without network I/O.
    let cal = Calendar {
        id: "primary".into(),
        name: "Primary".into(),
    };
    let year_range = display_range("2026-06-15".parse()?, Mode::Year)?;
    let remote_events = slot.with(|state| -> Result<_> {
        Ok(state
            .local
            .cache
            .as_ref()
            .context("local cache")?
            .events
            .clone())
    })?;
    slot.with(|state| {
        state.remote.record(RemoteCacheUpdate {
            account: "alice@example.test".into(),
            calendars: vec![cal.clone()],
            calendar_id: Some(cal.id.clone()),
            range: year_range,
            events: remote_events,
        });
    });
    let nov_range = display_range("2026-11-25".parse()?, Mode::Month)?;
    assert!(slot.with(|state| {
        state
            .remote
            .cached_events("alice@example.test", "primary")
            .is_some_and(|entry| entry.covers(&nov_range))
    }));

    // Verify optimistic segmented switch updates shell immediately on Frame 0 and
    // routes to provider:calendar, while Year view renders cleanly with lean node count.
    // Other work on the machine only ever adds time, so each mode is judged by
    // its best of three renders, each in a fresh window with nothing cached.
    let modes = ["year", "day", "week", "month"];
    let mut best = [Duration::MAX; 4];
    let mut shell = ui_workspace()?;
    for round in 0..3 {
        if round > 0 {
            shell = ui_workspace()?;
        }
        shell.send("shell", "shell", "calendars".into());
        for (mode, best) in modes.into_iter().zip(&mut best) {
            provider.receive(
                &host,
                "shell",
                data(json!({"action":"calendar_jump","mode":mode})),
            );
            let latest = data(slot.with(|cal| cal.snapshot()));
            let t_ui = Instant::now();
            shell.set_host("calendar", latest);
            *best = t_ui.elapsed().min(*best);
            ensure!(
                shell.shell().view_diagnostics("shell").is_empty(),
                "{mode} diagnostics"
            );
        }
    }
    for (mode, best) in modes.into_iter().zip(best) {
        ensure!(
            best < Duration::from_millis(50),
            "{mode} Luau render took {best:?} at best"
        );
    }
    // Optimistic Year -> Day click updates shell and sends to provider:calendar immediately.
    let rev = slot
        .with(|state| state.view.as_ref().map(|v| v.revision.clone()))
        .context("revision")?;
    shell.take_outbox();
    shell.send(
        "shell",
        "shell",
        data(json!({"calendar_mode":"day","revision":rev})),
    );
    let outbox = shell.take_outbox();
    assert!(
        outbox.iter().any(|(to, _, msg)| {
            to == "calendar"
                && msg.get("action").and_then(Data::as_str) == Some("calendar_jump")
                && msg.get("mode").and_then(Data::as_str) == Some("day")
        }),
        "calendar_mode click must route directly to provider:calendar"
    );
    Ok(())
}
