use {
    crate::provider::*,
    moonframe::{
        ListSource, WebDocumentSlot,
        moonframe_core::{AppLayer, Roots, Workspace},
    },
    std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::{Duration, Instant},
    },
};

fn add_message(
    archive: &mut Archive,
    root: &std::path::Path,
    mailbox: i64,
    index: i64,
    seen: bool,
    raw_tail: &str,
) -> Result<MessageId> {
    let raw = format!(
        "Message-ID: <click-{index}@example.org>\r\n\
         From: Sender {index} <sender{index}@example.org>\r\n\
         To: you@example.com\r\n\
         Subject: Click latency message {index}\r\n\
         Date: Mon, 13 Apr 2026 10:{:02}:{:02} +0000\r\n\
         {raw_tail}",
        (index / 60) % 60,
        index % 60
    );
    Ok(archive.ingest(
        &moonmail_mime::StalwartParser::default(),
        &FileBlobs::new(root),
        moonmail_store::IncomingMessage {
            account: "you@example.com",
            mailbox,
            origin: &format!("click-bench-{index}"),
            epoch: 0,
            uid: Some(index as u32),
            seen,
            starred: false,
            received_at: 1_776_000_000 + index,
            raw: raw.as_bytes(),
        },
    )?)
}

fn live_window_workspace() -> Workspace {
    let toolbox = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../app");
    let mut workspace = Workspace::open_for_window(
        Roots::bundled(
            toolbox,
            Vec::new(),
            AppLayer {
                path: PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/app")),
                keep: vec!["feedback".into()],
            },
        ),
        false,
        None,
        std::collections::BTreeMap::new(),
    );
    workspace.set_visible_mods_only(true);
    workspace
}

fn wait_until(mail: &mut Mail, mut ready: impl FnMut(&mut Mail) -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        mail.poll_background()?;
        mail.poll_reader()?;
        mail.poll_inspection()?;
        if ready(mail)? {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    anyhow::bail!("timed out waiting for background worker")
}

#[test]
fn push_wake_fires_immediately_when_workers_finish() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let small = add_message(&mut archive, dir.path(), inbox, 1, true, "\r\nSmall body")?;
    let big_attachment = "A".repeat(1024 * 1024 + 1024);
    let large_tail = format!(
        "MIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=b\r\n\r\n\
         --b\r\nContent-Type: text/plain\r\n\r\nLarge body\r\n\
         --b\r\nContent-Type: text/plain; name=\"big.txt\"\r\n\
         Content-Disposition: attachment; filename=\"big.txt\"\r\n\r\n\
         {big_attachment}\r\n--b--\r\n"
    );
    let large = add_message(&mut archive, dir.path(), inbox, 2, true, &large_tail)?;
    drop(archive);

    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_for_worker = Arc::clone(&wakes);
    let mut mail = Mail::new(dir.path().to_owned(), true).with_wake(Arc::new(move || {
        wakes_for_worker.fetch_add(1, Ordering::SeqCst);
    }));
    mail.initialize()?;
    mail.start_background();

    // Wait for initial related load, then reset wake counter before testing cold clicks.
    mail.select(small, true)?;
    wait_until(&mut mail, |m| Ok(m.related_page()?.is_some()))?;
    mail.reader_cache.invalidate_all();
    mail.related_cache.invalidate();
    let before = wakes.load(Ordering::SeqCst);

    let start = Instant::now();
    mail.select(large, true)?;
    wait_until(&mut mail, |m| {
        Ok(m.selected
            .as_ref()
            .is_some_and(|d| d.summary.id == large && !d.blob.is_empty())
            && !m.attachments.is_empty())
    })?;
    let elapsed = start.elapsed();
    assert!(
        wakes.load(Ordering::SeqCst) > before,
        "reader/related completion must push-wake provider immediately instead of waiting for tick()"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "large attachment load settled too slowly: {elapsed:?}"
    );
    // Switching back to small also wakes without hanging on a 100 ms poll interval.
    mail.reader_cache.invalidate_all();
    let before_small = wakes.load(Ordering::SeqCst);
    mail.select(small, true)?;
    wait_until(&mut mail, |m| {
        Ok(m.selected
            .as_ref()
            .is_some_and(|d| d.summary.id == small && !d.blob.is_empty()))
    })?;
    assert!(wakes.load(Ordering::SeqCst) > before_small);
    Ok(())
}

#[test]
fn neighbor_prefetch_hits_cache_synchronously_with_zero_disk_writes_in_warm_webkit() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let mut ids = Vec::new();
    for i in 1..=12 {
        ids.push(add_message(
            &mut archive,
            dir.path(),
            inbox,
            i,
            true,
            &format!("Content-Type: text/html\r\n\r\n<p>Body for message {i}</p>"),
        )?);
    }
    drop(archive);

    let web_slot = WebDocumentSlot::default();
    let mut mail = Mail::new(dir.path().to_owned(), true).with_web_documents(web_slot.clone());
    mail.initialize()?;
    mail.preferences.reader_renderer = crate::reader_backend::Renderer::Webkit;
    mail.start_background();

    // Clear any files created during initialize() so we verify warm clicks write zero files.
    if let Some(reader_dir) = &mail.reader_dir {
        for entry in std::fs::read_dir(reader_dir.path())? {
            let entry = entry?;
            let _ = std::fs::remove_file(entry.path());
        }
    }

    // Select row 6 (index 5) so neighbors 7, 5, 8, 4, 9, 3, 10, 2 get prefetched.
    let anchor = ids[5];
    mail.select(anchor, true)?;
    wait_until(&mut mail, |m| {
        let key_next = crate::reader_cache::ReaderCacheKey::new(
            ids[6],
            m.preferences.reader_renderer,
            &m.reader_font(),
            m.search_terms(),
        );
        let key_prev = crate::reader_cache::ReaderCacheKey::new(
            ids[4],
            m.preferences.reader_renderer,
            &m.reader_font(),
            m.search_terms(),
        );
        Ok(m.reader_cache.contains(&key_next) && m.reader_cache.contains(&key_prev))
    })?;

    // Clicking the prefetched next neighbor resolves synchronously on Frame 0.
    mail.select(ids[6], true)?;
    assert!(
        mail.reader_pending_gen.is_none(),
        "prefetched neighbor must resolve synchronously without waiting for ReaderWorker"
    );
    assert_eq!(mail.selected.as_ref().map(|d| d.summary.id), Some(ids[6]));
    assert!(
        mail.selected.as_ref().is_some_and(|d| !d.blob.is_empty()),
        "prefetched detail must be immediately populated"
    );
    let Some((style, body)) = web_slot.read(mail.reader_revision, true) else {
        anyhow::bail!("warm WebDocumentSlot must be populated immediately on cache hit");
    };
    assert!(!style.is_empty());
    assert!(body.contains("Body for message 7"));

    if mail.use_warm_webkit() {
        assert!(mail.html_url.is_empty() && mail.plain_url.is_empty());
        if let Some(reader_dir) = &mail.reader_dir {
            let files: Vec<_> = std::fs::read_dir(reader_dir.path())?
                .filter_map(Result::ok)
                .collect();
            assert!(
                files.is_empty(),
                "warm WebKit swap must not write per-click HTML files to disk, found {files:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn ordinary_selection_moves_skip_refresh_page_and_patch_unread_in_o1() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let mut ids = Vec::new();
    for i in 1..=60 {
        ids.push(add_message(
            &mut archive,
            dir.path(),
            inbox,
            i,
            i % 2 == 0,
            &format!("\r\nPlain text body {i}"),
        )?);
    }
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    mail.index_pending()?;
    mail.query.threaded = false;
    mail.refresh()?;
    // Populate list_source once.
    let _ = mail.publish_data()?;
    let page_gen_before = mail.page_generation;
    let list_ver_before = mail.list_version;

    // Select an already-read message: neither page_generation nor list_dirty should change.
    let read_id = ids[1]; // i=2, seen=true
    mail.select(read_id, true)?;
    assert_eq!(
        mail.page_generation, page_gen_before,
        "selecting a read message must not re-run refresh.page"
    );
    assert!(
        !mail.list_dirty,
        "selecting a read message must not rebuild MailListSource"
    );
    assert_eq!(mail.list_version, list_ver_before);

    // Select an unread message: mark_opened flips unread in memory via O(1) patch,
    // without running refresh.page or marking list_dirty.
    let unread_id = ids[2]; // i=3, seen=false
    let unread_row_idx = mail
        .page
        .rows
        .iter()
        .position(|r| r.id == unread_id)
        .context("unread row missing")?;
    assert!(mail.page.rows[unread_row_idx].unread);
    assert_eq!(
        mail.list_source.field(unread_row_idx, "unread"),
        Some(Data::Bool(true))
    );

    mail.select(unread_id, true)?;
    assert_eq!(
        mail.page_generation, page_gen_before,
        "opening an unread message in a flat inbox must patch in memory instead of running refresh.page"
    );
    assert!(
        !mail.list_dirty,
        "O(1) unread patch must not trigger a full MailListSource rebuild"
    );
    assert!(!mail.page.rows[unread_row_idx].unread);
    assert_eq!(
        mail.list_source.field(unread_row_idx, "unread"),
        Some(Data::Bool(false))
    );
    Ok(())
}

#[test]
fn live_window_workspace_renders_only_shell_on_mail_click_and_routes_move_directly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let first = add_message(&mut archive, dir.path(), inbox, 1, true, "\r\nFirst")?;
    let second = add_message(&mut archive, dir.path(), inbox, 2, true, "\r\nSecond")?;
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    let mut workspace = live_window_workspace();

    // Verify Next Message / Previous Message menu items route directly to provider:mail.
    let menus = workspace.menus();
    let message_menu = menus
        .iter()
        .find(|m| m.title == "Message")
        .context("missing Message menu")?;
    for label in ["Next Message", "Previous Message"] {
        let item = message_menu
            .items
            .iter()
            .find_map(|item| match item {
                moonframe::moonframe_core::MenuEntry::Item(cmd) if cmd.label == label => {
                    Some(&cmd.action)
                },
                _ => None,
            })
            .context("missing navigation menu item")?;
        assert!(
            matches!(
                item,
                moonframe::moonframe_core::Action::Send {
                    to: Some(target),
                    ..
                } if target == "provider:mail"
            ),
            "{label} must route directly to provider:mail without a shell Luau round-trip, got {item:?}"
        );
    }

    // Initial host push with visible_mods_only renders only shell (closed mods stay asleep).
    let before_initial = workspace.views_run();
    workspace.set_host("mail", mail.publish_data()?);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    assert_eq!(
        workspace.views_run() - before_initial,
        1,
        "mail publish must re-render only shell while closed mods stay asleep"
    );

    // Subsequent click publishes only re-render shell (1 view per click, down from 5).
    mail.select(first, true)?;
    let before_first = workspace.views_run();
    workspace.set_host("mail", mail.publish_data()?);
    assert_eq!(workspace.views_run() - before_first, 1);
    mail.select(second, true)?;
    let before_second = workspace.views_run();
    workspace.set_host("mail", mail.publish_data()?);
    assert_eq!(workspace.views_run() - before_second, 1);

    // Opening the Assistant panel mounts mail-agent on demand cleanly.
    let before_agent = workspace.views_run();
    workspace.send("shell", "shell", "toggle-agent".into());
    assert!(
        workspace.views_run() > before_agent + 1,
        "mounting mail-agent must render both shell and mail-agent"
    );
    assert!(
        workspace
            .slot("mail-agent")
            .is_some_and(|slot| slot.view().is_some()),
        "mounting mail-agent must render it immediately"
    );
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    Ok(())
}

#[test]
fn keyboard_navigation_advances_and_scrolls_without_rebuilding_list() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    for i in 1..=50 {
        add_message(
            &mut archive,
            dir.path(),
            inbox,
            i,
            true,
            &format!("\r\nMessage {i}"),
        )?;
    }
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    mail.query.threaded = false;
    mail.query.ascending = false;
    mail.refresh()?;
    let top_id = mail.page.rows[0].id;
    mail.select(top_id, true)?;
    let _ = mail.publish_data()?;

    let mut prev_seq = mail.scroll_seq;
    for step in 1..=25 {
        mail.handle(tests::data(json!({"action": "move", "value": "down"})))?;
        assert!(
            !mail.list_dirty,
            "keyboard navigation must not set list_dirty when scrolling to row {step}"
        );
        assert_eq!(mail.scroll_to_row, Some(step + 1));
        assert!(mail.scroll_seq > prev_seq);
        prev_seq = mail.scroll_seq;
        assert_eq!(
            mail.selected.as_ref().map(|d| d.summary.id),
            Some(mail.page.rows[step].id)
        );
    }
    Ok(())
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

#[test]
#[ignore]
fn bench_click_to_open_latency_before_vs_after() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let total = 2_000i64;
    for i in 1..=total {
        let raw_tail = format!(
            "Content-Type: text/html; charset=utf-8\r\n\r\n\
             <html><body><h1>Quarterly update #{i}</h1>\
             <p>Hello team, here are the numbers for sprint {i} and a \
             <a href=\"https://example.org/report/{i}\">report link</a>.</p>\
             <p>More details follow in paragraph two for realistic sanitization work.</p>\
             </body></html>"
        );
        add_message(&mut archive, dir.path(), inbox, i, i % 3 != 0, &raw_tail)?;
    }
    drop(archive);

    let web_slot = WebDocumentSlot::default();
    let mut mail = Mail::new(dir.path().to_owned(), true).with_web_documents(web_slot);
    mail.initialize()?;
    mail.query.threaded = false;
    mail.query.ascending = false;
    mail.refresh()?;
    mail.start_background();

    let rows: Vec<MessageId> = mail.page.rows.iter().map(|r| r.id).collect();
    let samples = 40usize;

    // 1. BEFORE simulation: cold uncached click (disk HTML write + reader worker + related worker
    //    + legacy 5-view Workspace::open where all mods re-render on every publish).
    let mut legacy_ws = tests::bundled_workspace()?;
    legacy_ws.set_host("mail", mail.publish_data()?);
    let mut cold_legacy_ms = Vec::with_capacity(samples);
    mail.web_documents_attached = false;
    for &id in &rows[10..10 + samples] {
        mail.reader_cache.invalidate_all();
        mail.related_cache.invalidate();
        let start = Instant::now();
        mail.select(id, true)?;
        if let Some(generation) = mail.reader_pending_gen
            && let Some(worker) = &mail.reader_worker
        {
            worker.wait_generation(generation, Duration::from_secs(2));
            mail.poll_reader()?;
        }
        if mail.related_cache.has_pending()
            && let Some(worker) = &mail.background
        {
            worker.wait_related(
                mail.related_cache.pending_generation(),
                Duration::from_secs(2),
            );
            mail.poll_background()?;
        }
        let payload = mail.publish_data()?;
        legacy_ws.set_host("mail", payload);
        cold_legacy_ms.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    cold_legacy_ms.sort_by(f64::total_cmp);

    // 2. AFTER: warm neighbor-prefetched click (zero disk writes via WebDocumentSlot +
    //    O(1) unread patch + live 1-view Workspace::open_for_window).
    mail.web_documents_attached = true;
    let mut live_ws = live_window_workspace();
    live_ws.set_host("mail", mail.publish_data()?);
    let mut warm_after_ms = Vec::with_capacity(samples);
    mail.select(rows[100], true)?;
    for &target in rows.iter().skip(101).take(samples) {
        wait_until(&mut mail, |m| {
            let key = crate::reader_cache::ReaderCacheKey::new(
                target,
                m.preferences.reader_renderer,
                &m.reader_font(),
                m.search_terms(),
            );
            Ok(m.reader_cache.contains(&key))
        })?;
        let start = Instant::now();
        mail.select(target, true)?;
        let payload = mail.publish_data()?;
        live_ws.set_host("mail", payload);
        warm_after_ms.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    warm_after_ms.sort_by(f64::total_cmp);

    eprintln!(
        "\n=== Click-to-Open Pipeline ({total} msgs, {samples} samples) ===\n\
         Cold uncached + 5-view Luau + disk HTML:  p50 = {:.2} ms  p95 = {:.2} ms  max = {:.2} ms\n\
         Warm prefetch + 1-view Luau + warm slot:  p50 = {:.2} ms  p95 = {:.2} ms  max = {:.2} ms\n",
        percentile(&cold_legacy_ms, 0.50),
        percentile(&cold_legacy_ms, 0.95),
        cold_legacy_ms.last().copied().unwrap_or(0.0),
        percentile(&warm_after_ms, 0.50),
        percentile(&warm_after_ms, 0.95),
        warm_after_ms.last().copied().unwrap_or(0.0),
    );
    Ok(())
}

#[test]
fn search_open_from_outbox_clears_outbox_active_for_move_navigation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    for i in 1..=4 {
        add_message(
            &mut archive,
            dir.path(),
            inbox,
            i,
            true,
            &format!("Content-Type: text/plain\r\n\r\nQuarterly report item {i}\r\n"),
        )?;
    }
    let predicate = moonmail_search::parse_query("Quarterly")?;
    let saved_id = archive.save_search("Reports", "Quarterly", &predicate)?;
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    mail.index_pending()?;
    mail.query.threaded = false;
    mail.refresh()?;

    // Queue an outbox entry and enter the Outbox pane.
    let frozen = FileBlobs::new(dir.path())
        .put(b"From: you@example.com\r\nTo: peer@example.com\r\nSubject: Queued\r\n\r\nHi\r\n")?;
    let queued = mail.write_high("queue_outbox_for_test", move |archive| {
        archive.queue(
            &Draft {
                id: "outbox-search-test".into(),
                subject: "Queued".into(),
                ..Default::default()
            },
            "you@example.com",
            &frozen,
            &["peer@example.com".into()],
        )
    })?;
    mail.handle(tests::data(json!({"action": "outbox_open"})))?;
    assert!(mail.outbox_active);
    assert_eq!(mail.outbox_reader.id, Some(queued));

    // Open a saved search directly from Outbox: this switches the shell back to
    // the mail pane, so `move` must navigate the search results, not Outbox.
    mail.handle(tests::data(json!({
        "action": "search_open",
        "id": saved_id,
        "source": "Quarterly",
    })))?;
    assert!(
        !mail.outbox_active,
        "search_open must clear outbox_active so direct move keys navigate mail"
    );
    let before_selected = mail.selected.as_ref().map(|d| d.summary.id);
    mail.handle(tests::data(json!({"action": "move", "value": "down"})))?;
    let after_selected = mail.selected.as_ref().map(|d| d.summary.id);
    assert_ne!(
        before_selected, after_selected,
        "move down after search_open must advance the mail selection"
    );
    Ok(())
}

#[test]
fn selecting_unread_reply_in_expanded_thread_clears_child_and_thread_unread() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;

    // Build a 2-message thread: read root + unread reply, plus a newer
    // unrelated read message so `initialize()` opens the unrelated message
    // instead of marking our thread's reply read during startup.
    let root_id = add_message(
        &mut archive,
        dir.path(),
        inbox,
        1,
        true,
        "Content-Type: text/plain\r\n\r\nRead root body\r\n",
    )?;
    let reply_id = add_message(
        &mut archive,
        dir.path(),
        inbox,
        2,
        false,
        "In-Reply-To: <click-1@example.org>\r\n\
         References: <click-1@example.org>\r\n\
         Content-Type: text/plain\r\n\r\n\
         Unread reply body\r\n",
    )?;
    let _other_id = add_message(
        &mut archive,
        dir.path(),
        inbox,
        3,
        true,
        "Content-Type: text/plain\r\n\r\nNewer unrelated message\r\n",
    )?;
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    mail.query.threaded = true;
    mail.refresh()?;

    // Locate the 2-message thread row in `page.rows`.
    let thread_row = mail
        .page
        .rows
        .iter()
        .find(|row| row.thread_count == 2)
        .context("expected grouped 2-message thread row")?
        .clone();
    let head_id = thread_row.id;
    let child_id = if head_id == root_id {
        reply_id
    } else {
        root_id
    };
    // Ensure the child (not the head row in `page.rows`) is the unread message.
    if child_id == root_id {
        mail.write_high("mark_head_read", move |archive| {
            archive.mark_opened(head_id)
        })?;
        mail.write_high("mark_child_unread", move |archive| {
            archive.set_seen_for_ids(&[child_id], false)
        })?;
        mail.refresh()?;
    }
    let thread_row = mail
        .page
        .rows
        .iter()
        .find(|row| row.id == head_id)
        .context("thread head row missing")?;
    assert!(
        thread_row.unread,
        "grouped thread row must be unread while its child reply is unread"
    );

    // Expand the thread so the unread child is shown beneath the head.
    mail.handle(tests::data(json!({"action": "expand", "id": head_id.0})))?;
    let _ = mail.publish_data()?;
    assert!(
        mail.expanded.contains_key(&head_id),
        "thread must be expanded"
    );

    // Opening the unread child inside the expanded thread must clear unread on
    // both the child row and its grouped thread row.
    mail.select(child_id, true)?;
    let _ = mail.publish_data()?;
    let updated_head = mail
        .page
        .rows
        .iter()
        .find(|row| row.id == head_id)
        .context("thread head row missing after selecting child")?;
    assert!(
        !updated_head.unread,
        "grouped thread row must clear unread after opening its unread reply"
    );
    let len = ListSource::len(mail.list_source.as_ref());
    assert!(
        len >= 3,
        "expanded thread must expose the unrelated row plus head and child rows"
    );
    let mut saw_head = false;
    let mut saw_child = false;
    for idx in 0..len {
        let row_id = ListSource::field(mail.list_source.as_ref(), idx, "id");
        let unread = ListSource::field(mail.list_source.as_ref(), idx, "unread");
        if row_id == Some(Data::Integer(child_id.0 as i64)) {
            saw_child = true;
            assert_eq!(
                unread,
                Some(Data::Bool(false)),
                "expanded child row must be marked read"
            );
        } else if row_id == Some(Data::Integer(head_id.0 as i64)) {
            saw_head = true;
            assert_eq!(
                unread,
                Some(Data::Bool(false)),
                "grouped head row must be marked read"
            );
        }
    }
    assert!(
        saw_head && saw_child,
        "expanded thread list must contain both head and child rows"
    );
    Ok(())
}

#[test]
fn canceled_worker_load_cannot_overwrite_cached_reader_files_in_file_mode() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let msg_a = add_message(
        &mut archive,
        dir.path(),
        inbox,
        1,
        true,
        &format!(
            "Content-Type: text/html; charset=utf-8\r\n\r\n<html><body><p>STALE-MESSAGE-A {}</p></body></html>",
            "padding ".repeat(4000)
        ),
    )?;
    let msg_b = add_message(
        &mut archive,
        dir.path(),
        inbox,
        2,
        true,
        "Content-Type: text/html; charset=utf-8\r\n\r\n<html><body><p>ACTIVE-MESSAGE-B</p></body></html>",
    )?;
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.preferences.reader_renderer = crate::reader_backend::Renderer::Webkit;
    mail.web_documents_attached = false;
    mail.initialize()?;
    mail.query.threaded = false;
    mail.refresh()?;
    mail.start_background();

    // Warm Message B in the reader cache while keeping Message A uncached.
    mail.select(msg_b, true)?;
    wait_until(&mut mail, |m| {
        let key = crate::reader_cache::ReaderCacheKey::new(
            msg_b,
            crate::reader_backend::Renderer::Webkit,
            &m.reader_font(),
            m.search_terms(),
        );
        Ok(m.reader_pending_gen.is_none() && m.reader_cache.contains(&key))
    })?;
    mail.reader_cache.invalidate_message(msg_a);

    // Repeat rapidly: dispatch uncached Message A to the worker, then
    // immediately switch to cached Message B (file-backed WebKit path).
    for _ in 0..8 {
        mail.reader_cache.invalidate_message(msg_a);
        mail.select(msg_a, true)?;
        mail.select(msg_b, true)?;
        // Let any canceled worker load finish and drain replies.
        std::thread::sleep(Duration::from_millis(20));
        mail.poll_reader()?;

        assert_eq!(mail.selected.as_ref().map(|d| d.summary.id), Some(msg_b));
        let html_path = url::Url::parse(&mail.html_url)?
            .to_file_path()
            .map_err(|()| anyhow::anyhow!("invalid html_url: {}", mail.html_url))?;
        let html_contents = std::fs::read_to_string(&html_path)?;
        assert!(
            html_contents.contains("ACTIVE-MESSAGE-B")
                && !html_contents.contains("STALE-MESSAGE-A"),
            "canceled worker load must never overwrite active Message B HTML file"
        );
    }
    Ok(())
}
