use crate::provider::perf_tests::*;

/// Times clicks on a copy of a real archive. Never point it at the live
/// archive: selecting marks messages read.
/// `MOONMAIL_MSGVAULT=0 MOONMAIL_PERF_ROOT=/path/to/copy cargo test --release
/// -p moonmail-app perf_tests -- --ignored --nocapture`
#[test]
#[ignore]
fn select_latency_on_real_archive() -> Result<()> {
    let root: PathBuf = std::env::var("MOONMAIL_PERF_ROOT")?.into();
    let mut mail = Mail::new(root, false);
    mail.initialize()?;
    mail.start_background();
    let ids: Vec<_> = mail
        .page
        .rows
        .iter()
        .skip(1)
        .take(8)
        .map(|row| row.id)
        .collect();
    for id in ids {
        let start = Instant::now();
        mail.select(id, true)?;
        let click = start.elapsed();
        let start = Instant::now();
        mail.snapshot()?;
        let snapshot = start.elapsed();
        let start = Instant::now();
        wait(&mut mail, |mail| Ok(mail.related_page()?.is_some()))?;
        eprintln!(
            "message {}: click {click:.1?}, snapshot {snapshot:.1?}, correspondence after {:.1?}",
            id.0,
            start.elapsed()
        );
    }
    Ok(())
}

#[test]
fn date_ascending_puts_newest_at_bottom_loads_full_inbox_and_correspondence_is_instant()
-> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let mut rare_ids = Vec::new();
    for n in 1..=250u32 {
        let sender = if n % 50 == 0 {
            "rare.peer@example.org"
        } else {
            "bulk.sender@example.org"
        };
        let raw = format!(
            "From: {sender}\r\nTo: you@example.com\r\nSubject: Synthetic #{n}\r\nMessage-ID: <m-{n}@example.org>\r\n\r\nSynthetic body {n}"
        );
        let id = archive.ingest(
            &moonmail_mime::StalwartParser::default(),
            &FileBlobs::new(dir.path()),
            moonmail_store::IncomingMessage {
                account: "you@example.com",
                mailbox: inbox,
                origin: &format!("seq:{n}"),
                epoch: 0,
                uid: Some(n),
                seen: true,
                starred: false,
                received_at: 1_700_000_000 + i64::from(n) * 60,
                raw: raw.as_bytes(),
            },
        )?;
        if n % 50 == 0 {
            rare_ids.push(id);
        }
    }
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    mail.start_background();

    // All 250 messages load continuously into one virtualized list (not capped at 75).
    assert_eq!(mail.page.rows.len(), 250);
    assert!(!mail.query.ascending);
    let newest_before = mail.page.rows[0].id;
    let oldest_before = mail.page.rows[249].id;

    // Flip Date sort to ascending (oldest -> newest, most recent at the bottom) in memory.
    mail.refresh_list_source()?;
    mail.handle(tests::data(json!({"action":"sort","field":"date"})))?;
    assert!(mail.query.ascending);
    assert_eq!(mail.page.rows.len(), 250);
    assert_eq!(mail.page.rows.first().map(|r| r.id), Some(oldest_before));
    assert_eq!(mail.page.rows.last().map(|r| r.id), Some(newest_before));
    assert_eq!(mail.scroll_to_row, Some(250));

    // Refresh virtual list source (O(1) reversal), then verify clicking a read message does NOT rebuild it.
    mail.refresh_list_source()?;
    assert_eq!(moonframe::ListSource::len(mail.list_source.as_ref()), 250);
    assert!(matches!(
        mail.list_source.row_at(0),
        Some(crate::list_source::MailListRow::Message(m)) if m.id == oldest_before.0
    ));
    assert!(matches!(
        mail.list_source.row_at(249),
        Some(crate::list_source::MailListRow::Message(m)) if m.id == newest_before.0
    ));
    let version_before_click = mail.list_version;
    let rare_target = rare_ids[0];
    mail.select(rare_target, true)?;
    mail.refresh_list_source()?;
    assert_eq!(
        mail.list_version, version_before_click,
        "clicking a read message must not rebuild the virtual list source"
    );

    // Indexed Correspondence query completes quickly and caches in LRU for 0ms revisits.
    let worker_start = Instant::now();
    wait(&mut mail, |mail| Ok(mail.related_page()?.is_some()))?;
    assert!(
        worker_start.elapsed() < Duration::from_secs(1),
        "correspondence worker should complete quickly"
    );
    let related = mail.related_page()?.context("missing related page")?;
    assert_eq!(related.anchor.id, rare_target);
    assert_eq!(related.rows.len(), 4);

    // Switch away and back: warm LRU hit is available immediately on Frame 0.
    mail.select(rare_ids[1], true)?;
    wait(&mut mail, |mail| Ok(mail.related_page()?.is_some()))?;
    mail.select(rare_target, true)?;
    assert_eq!(
        mail.related_page()?.map(|p| p.anchor.id),
        Some(rare_target),
        "revisiting a recent message must hit the Correspondence LRU cache immediately"
    );

    // A newly arriving message appends at the very bottom in Date-ascending mode.
    let fresh_raw = b"From: fresh@example.org\r\nTo: you@example.com\r\nSubject: Brand new\r\nMessage-ID: <fresh@example.org>\r\n\r\nFresh body";
    let stored = moonmail_store::StoredMime::prepare(
        &moonmail_mime::StalwartParser::default(),
        &FileBlobs::new(dir.path()),
        fresh_raw,
    )?;
    let fresh_id = mail.write_high("test_ingest_fresh", move |archive| {
        archive.ingest_stored_with_keywords(
            moonmail_store::IncomingMessage {
                account: "you@example.com",
                mailbox: inbox,
                origin: "seq:251",
                epoch: 0,
                uid: Some(251),
                seen: false,
                starred: false,
                received_at: 1_700_100_000,
                raw: stored,
            },
            &[],
        )
    })?;
    mail.refresh()?;
    assert_eq!(mail.page.rows.len(), 251);
    assert_eq!(
        mail.page.rows.last().map(|r| r.id),
        Some(fresh_id),
        "new email must append at the bottom when sorted Date ascending"
    );

    // Persisted sort preference survives restart and selects the newest email at the bottom.
    drop(mail);
    let mut reopened = Mail::new(dir.path().to_owned(), true);
    reopened.initialize()?;
    assert!(reopened.query.ascending);
    assert_eq!(
        reopened.selected.as_ref().map(|d| d.summary.id),
        Some(fresh_id)
    );
    assert_eq!(reopened.scroll_to_row, Some(251));
    Ok(())
}

#[test]
fn unlimited_correspondence_and_virtual_list_sources_have_no_cap() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let blobs = FileBlobs::new(dir.path());
    let parser = moonmail_mime::StalwartParser::default();

    // Create 520 messages exchanged with the same correspondent (exceeds old 200 and 500 caps).
    let mut first_id = None;
    for n in 1..=520u32 {
        let raw = format!(
            "From: heavy@example.org\r\nTo: you@example.com\r\nSubject: Heavy #{n}\r\nMessage-ID: <h-{n}@example.org>\r\n\r\nBody {n}"
        );
        let id = archive.ingest(
            &parser,
            &blobs,
            moonmail_store::IncomingMessage {
                account: "you@example.com",
                mailbox: inbox,
                origin: &format!("heavy:{n}"),
                epoch: 0,
                uid: Some(n),
                seen: true,
                starred: false,
                received_at: 1_700_000_000 + i64::from(n) * 60,
                raw: raw.as_bytes(),
            },
        )?;
        if first_id.is_none() {
            first_id = Some(id);
        }
    }
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    mail.start_background();

    assert_eq!(mail.page.rows.len(), 520);
    assert!(mail.page.next.is_none());

    let anchor_id = first_id.context("missing first id")?;
    mail.select(anchor_id, true)?;
    wait(&mut mail, |mail| Ok(mail.related_page()?.is_some()))?;

    let related = mail.related_page()?.context("missing related page")?;
    assert_eq!(related.anchor.id, anchor_id);
    assert_eq!(related.rows.len(), 519);
    assert!(
        related.next.is_none(),
        "correspondence must not truncate at 200 or 500"
    );

    let published = mail.publish_data()?;
    assert_eq!(
        published.get("related_count").and_then(Data::as_i64),
        Some(520)
    );
    assert_eq!(
        published.get("related_more").and_then(Data::as_bool),
        Some(false)
    );
    let Some(Data::VirtualList(rows)) = published.get("rows") else {
        anyhow::bail!("published rows must be a Data::VirtualList");
    };
    let Some(Data::VirtualList(related_rows)) = published.get("related_rows") else {
        anyhow::bail!("published related_rows must be a Data::VirtualList");
    };
    assert_eq!(rows.len(), 520);
    assert_eq!(related_rows.len(), 520);
    assert_eq!(
        related_rows.field(0, "id").and_then(|value| value.as_i64()),
        Some(anchor_id.0 as i64)
    );
    assert!(
        rows.field(0, "date_fmt")
            .and_then(|value| value
                .get("compact")
                .and_then(Data::as_str)
                .map(str::to_owned))
            .is_some(),
        "lazy date_fmt must format on demand for visible rows"
    );

    // Scramble Mode stays backed by the full zero-copy VirtualList as well.
    mail.handle(tests::data(json!({"action": "toggle_scramble"})))?;
    let scrambled = mail.publish_data()?;
    assert_eq!(
        scrambled.get("scrambled").and_then(Data::as_bool),
        Some(true)
    );
    let Some(Data::VirtualList(scrambled_rows)) = scrambled.get("rows") else {
        anyhow::bail!("scrambled rows must remain a Data::VirtualList");
    };
    assert_eq!(scrambled_rows.len(), 520);

    // Render the real Moonmail Luau shell against the VirtualList payload and
    // verify scoped ui.list scrolling works without errors or full view() reruns.
    mail.handle(tests::data(json!({"action": "toggle_scramble"})))?;
    mail.handle(tests::data(
        json!({"action": "layout", "value": "mailmate"}),
    ))?;
    let published = mail.publish_data()?;
    let list_key = published
        .get("list_key")
        .and_then(Data::as_str)
        .context("missing list_key")?
        .to_owned();
    let list_id = format!("messages-{list_key}");

    let mut workspace = tests::ui_workspace()?;
    workspace.set_host("mail", published);
    assert!(
        workspace.problems().is_empty(),
        "shell rendered problems with VirtualList: {:?}",
        workspace.problems()
    );
    let initial_list = workspace
        .list("shell", &list_id)
        .context("missing messages ui.list in shell view")?;
    assert_eq!(initial_list.count, 520);
    assert_eq!(
        initial_list.scrollbar,
        moonframe::moonframe_core::ListScrollbar::Always
    );
    let views_before_scroll = workspace.views_run();

    workspace.set_list_window(
        "shell",
        &list_id,
        moonframe::moonframe_core::ListWindow {
            start: 300,
            len: 20,
        },
    );
    assert!(
        workspace.problems().is_empty(),
        "scoped scroll rendered problems: {:?}",
        workspace.problems()
    );
    assert_eq!(
        workspace.views_run(),
        views_before_scroll,
        "scrolling ui.list must evaluate rows in place without re-running shell view()"
    );
    let scrolled_list = workspace
        .list("shell", &list_id)
        .context("missing messages ui.list after scoped scroll")?;
    assert_eq!(scrolled_list.start, 300);
    assert_eq!(scrolled_list.rows.len(), 20);
    let scrolled_tree = format!("{:?}", scrolled_list.rows);
    assert!(
        scrolled_tree.contains("Heavy #220"),
        "expected row 301 (Heavy #220 in date-desc order) in scrolled window"
    );
    Ok(())
}

#[test]
fn opening_next_email_keeps_previous_reader_and_correspondence_until_loaded() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let blobs = FileBlobs::new(dir.path());
    let parser = moonmail_mime::StalwartParser::default();

    let first_raw = concat!(
        "From: alice@example.org\r\n",
        "To: you@example.com\r\n",
        "Subject: First HTML mail\r\n",
        "Message-ID: <first@example.org>\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: text/html; charset=utf-8\r\n\r\n",
        "<html><body><p>First body</p></body></html>"
    );
    let second_raw = concat!(
        "From: bob@example.org\r\n",
        "To: you@example.com\r\n",
        "Subject: Second HTML mail\r\n",
        "Message-ID: <second@example.org>\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: text/html; charset=utf-8\r\n\r\n",
        "<html><body><p>Second body</p></body></html>"
    );
    let first_id = archive.ingest(
        &parser,
        &blobs,
        moonmail_store::IncomingMessage {
            account: "you@example.com",
            mailbox: inbox,
            origin: "smooth:1",
            epoch: 0,
            uid: Some(1),
            seen: true,
            starred: false,
            received_at: 1_700_000_000,
            raw: first_raw.as_bytes(),
        },
    )?;
    let second_id = archive.ingest(
        &parser,
        &blobs,
        moonmail_store::IncomingMessage {
            account: "you@example.com",
            mailbox: inbox,
            origin: "smooth:2",
            epoch: 0,
            uid: Some(2),
            seen: true,
            starred: false,
            received_at: 1_700_000_060,
            raw: second_raw.as_bytes(),
        },
    )?;
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    mail.preferences.reader_renderer = crate::reader_backend::Renderer::Native;
    mail.start_background();

    // Load first email + its correspondence completely.
    mail.select(first_id, true)?;
    wait(&mut mail, |mail| {
        Ok(mail
            .loaded_selected
            .as_ref()
            .is_some_and(|d| d.summary.id == first_id)
            && mail.related_page()?.is_some())
    })?;
    let initial = mail.publish_data()?;
    assert_eq!(
        initial
            .get("reader_selected")
            .and_then(|v| v.get("summary"))
            .and_then(|v| v.get("id"))
            .and_then(Data::as_i64),
        Some(first_id.0 as i64)
    );
    assert_eq!(
        initial
            .get("reader_selected")
            .and_then(|v| v.get("html"))
            .and_then(Data::as_bool),
        Some(true)
    );
    let initial_rev = mail.reader_revision;

    // Click an uncached second email, then immediately publish BEFORE polling workers:
    // reader_selected and related_rows MUST keep first email intact (no blanking).
    mail.reader_cache.invalidate_all();
    mail.related_cache.invalidate();
    mail.select(second_id, true)?;
    let mid = mail.publish_data()?;
    assert_eq!(
        mid.get("anchor").and_then(Data::as_i64),
        Some(second_id.0 as i64),
        "anchor updates immediately so the clicked row highlights on Frame 0"
    );
    assert_eq!(
        mid.get("reader_selected")
            .and_then(|v| v.get("summary"))
            .and_then(|v| v.get("id"))
            .and_then(Data::as_i64),
        Some(first_id.0 as i64),
        "reader must stay on the previous email instead of flashing a blank stub"
    );
    assert_eq!(
        mid.get("reader_selected")
            .and_then(|v| v.get("html"))
            .and_then(Data::as_bool),
        Some(true),
        "reader html flag must not flip to false before the new document is ready"
    );
    assert_eq!(
        mid.get("related_loading").and_then(Data::as_bool),
        Some(false),
        "correspondence must keep the previous list visible instead of flashing Loading…"
    );
    let Some(Data::VirtualList(mid_related)) = mid.get("related_rows") else {
        anyhow::bail!("missing related_rows VirtualList during transition");
    };
    assert_eq!(mid_related.len(), 1);
    assert_eq!(
        mid_related.field(0, "id").and_then(|v| v.as_i64()),
        Some(first_id.0 as i64)
    );

    // Once workers finish, both reader and correspondence swap atomically to the second email.
    wait(&mut mail, |mail| {
        Ok(mail
            .loaded_selected
            .as_ref()
            .is_some_and(|d| d.summary.id == second_id)
            && mail.related_page()?.is_some())
    })?;
    let after = mail.publish_data()?;
    assert!(mail.reader_revision > initial_rev);
    assert_eq!(
        after
            .get("reader_selected")
            .and_then(|v| v.get("summary"))
            .and_then(|v| v.get("id"))
            .and_then(Data::as_i64),
        Some(second_id.0 as i64)
    );
    assert_eq!(
        after
            .get("reader_selected")
            .and_then(|v| v.get("html"))
            .and_then(Data::as_bool),
        Some(true)
    );
    let Some(Data::VirtualList(after_related)) = after.get("related_rows") else {
        anyhow::bail!("missing related_rows VirtualList after load");
    };
    assert_eq!(after_related.len(), 1);
    assert_eq!(
        after_related.field(0, "id").and_then(|v| v.as_i64()),
        Some(second_id.0 as i64)
    );
    Ok(())
}

#[test]
fn flagged_and_selected_rows_use_custom_flag_icon_and_selection_tiers() -> Result<()> {
    let flag_svg = crate::AppAssets::get("icons/app-flag.svg")
        .context("custom app-flag.svg icon must be embedded in AppAssets")?;
    let flag_svg_text = std::str::from_utf8(&flag_svg.data)?;
    assert!(flag_svg_text.contains("fill=\"currentColor\""));
    assert!(flag_svg_text.contains("<path"));

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let blobs = FileBlobs::new(dir.path());
    let parser = moonmail_mime::StalwartParser::default();

    let first_raw = concat!(
        "From: alice@example.org\r\n",
        "To: you@example.com\r\n",
        "Subject: Flagged selected row\r\n",
        "Message-ID: <flag-1@example.org>\r\n\r\n",
        "Body 1"
    );
    let second_raw = concat!(
        "From: alice@example.org\r\n",
        "To: you@example.com\r\n",
        "Subject: Flagged unselected row\r\n",
        "Message-ID: <flag-2@example.org>\r\n\r\n",
        "Body 2"
    );
    let first_id = archive.ingest(
        &parser,
        &blobs,
        moonmail_store::IncomingMessage {
            account: "you@example.com",
            mailbox: inbox,
            origin: "flag:1",
            epoch: 0,
            uid: Some(1),
            seen: false,
            starred: true,
            received_at: 1_700_000_000,
            raw: first_raw.as_bytes(),
        },
    )?;
    let _second_id = archive.ingest(
        &parser,
        &blobs,
        moonmail_store::IncomingMessage {
            account: "you@example.com",
            mailbox: inbox,
            origin: "flag:2",
            epoch: 0,
            uid: Some(2),
            seen: true,
            starred: true,
            received_at: 1_700_000_060,
            raw: second_raw.as_bytes(),
        },
    )?;
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    mail.start_background();
    mail.handle(tests::data(
        json!({"action": "layout", "value": "mailmate"}),
    ))?;
    mail.select(first_id, true)?;
    wait(&mut mail, |mail| {
        Ok(mail
            .loaded_selected
            .as_ref()
            .is_some_and(|d| d.summary.id == first_id)
            && mail.related_page()?.is_some())
    })?;

    let published = mail.publish_data()?;
    let list_key = published
        .get("list_key")
        .and_then(Data::as_str)
        .context("missing list_key")?
        .to_owned();
    let list_id = format!("messages-{list_key}");

    let mut workspace = tests::ui_workspace()?;
    workspace.set_host("mail", published);
    assert!(
        workspace.problems().is_empty(),
        "shell rendered problems: {:?}",
        workspace.problems()
    );

    let shell_tree = format!("{:?}", workspace.shell().view());
    assert!(
        !shell_tree.contains('⚑'),
        "table view must not render Unicode flag emoji/glyph ⚑"
    );
    assert!(
        shell_tree.contains("app-flag"),
        "table header must render custom app-flag vector icon"
    );

    let flag_normal = format!("light: {}, dark: {}", 0xdc26_26ff_u32, 0xef44_44ff_u32);
    let flag_selected = format!("light: {}, dark: {}", 0xff6b_6bff_u32, 0xff6b_6bff_u32);
    let white_text = format!("light: {}, dark: {}", 0xffff_ffff_u32, 0xffff_ffff_u32);

    let primary_list = workspace
        .list("shell", &list_id)
        .context("missing primary messages ui.list")?;
    let primary_tree = format!("{:?}", primary_list.rows);
    assert!(primary_tree.contains("mail-table-row-primary-selected"));
    assert!(primary_tree.contains("app-flag"));
    assert!(primary_tree.contains(&flag_selected));
    assert!(primary_tree.contains(&flag_normal));
    assert!(primary_tree.contains(&white_text));

    let related_list = workspace
        .list("shell", "related-pairs-date-false")
        .context("missing correspondence ui.list")?;
    let related_tree = format!("{:?}", related_list.rows);
    assert!(
        !related_tree.contains("mail-table-row-primary-selected"),
        "correspondence rows must keep soft blue selection rather than bright primary selection"
    );

    // Card view (Apple Mail layout) also renders custom app-flag icons and selected colors.
    mail.handle(tests::data(json!({"action": "layout", "value": "mail"})))?;
    let card_published = mail.publish_data()?;
    let card_list_key = card_published
        .get("list_key")
        .and_then(Data::as_str)
        .context("missing card list_key")?
        .to_owned();
    let card_list_id = format!("mail-cards-{card_list_key}");
    workspace.set_host("mail", card_published);
    assert!(workspace.problems().is_empty());
    let card_list = workspace
        .list("shell", &card_list_id)
        .context("missing mail-cards ui.list")?;
    let card_tree = format!("{:?}", card_list.rows);
    assert!(card_tree.contains("mail-card-row-selected"));
    assert!(card_tree.contains("app-flag"));
    assert!(card_tree.contains(&flag_selected));
    assert!(card_tree.contains(&flag_normal));
    Ok(())
}

#[test]
fn a_background_write_reads_the_page_on_a_worker_and_a_click_overrides_it() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let other = archive.mailbox("you@example.com", "Other")?;
    for n in 1..=3 {
        add(&mut archive, dir.path(), inbox, n, "\r\nBody")?;
    }
    let elsewhere = add(&mut archive, dir.path(), other, 10, "\r\nBody")?;
    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    mail.start_background();
    mail.query.mailbox = Some(inbox);
    mail.refresh()?;
    assert_eq!(mail.page.rows.len(), 3);

    // Sync writes on another connection; the tick does not scan the folder.
    add(&mut archive, dir.path(), inbox, 4, "\r\nBody")?;
    assert!(mail.refresh_in_background()?, "the page is queued");
    assert_eq!(
        mail.page.rows.len(),
        3,
        "the page is read off the UI thread"
    );
    wait(&mut mail, |mail| Ok(mail.page.rows.len() == 4))?;
    // The Inbox unread count comes from the worker with the list counts.
    wait(&mut mail, |mail| {
        Ok(mail.snapshot()?["inbox_unread"] == json!(4))
    })?;

    // A click after the request wins over the late background page.
    mail.refresh_in_background()?;
    mail.query.mailbox = Some(other);
    mail.refresh()?;
    let deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < deadline {
        mail.poll_background()?;
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        mail.page.rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        [elsewhere]
    );
    Ok(())
}

/// Benchmarks `build_list_rows` and full Luau workspace view evaluation across
/// layouts on a 2,000-message synthetic inbox:
/// `cargo test --locked --release -p moonmail-app bench_list_build_and_layout_render -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_list_build_and_layout_render() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let parser = moonmail_mime::StalwartParser::default();
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    for n in 1..=2_000u32 {
        let raw = format!(
            "From: Peer {n} <peer{n}@example.org>\r\nTo: you@example.com\r\nSubject: Synthetic status update #{n}\r\nMessage-ID: <bench-{n}@example.org>\r\n\r\nSynthetic preview snippet line for message {n} covering release notes and action items."
        );
        archive.ingest(
            &parser,
            &blobs,
            moonmail_store::IncomingMessage {
                account: "you@example.com",
                mailbox: inbox,
                origin: &format!("bench:{n}"),
                epoch: 0,
                uid: Some(n),
                seen: n % 3 != 0,
                starred: n % 17 == 0,
                received_at: 1_700_000_000 + i64::from(n) * 600,
                raw: raw.as_bytes(),
            },
        )?;
    }
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    let mut workspace = tests::bundled_workspace()?;

    let report = |label: &str, mut samples: Vec<Duration>| {
        samples.sort_unstable();
        let median = samples[samples.len() / 2];
        let p95 = samples[(samples.len() * 95) / 100];
        eprintln!(
            "BENCH {label}: median={:.3}ms p95={:.3}ms (n={})",
            median.as_secs_f64() * 1000.0,
            p95.as_secs_f64() * 1000.0,
            samples.len()
        );
    };

    for layout in ["mail", "mailmate", "moonmail", "zen"] {
        mail.handle(tests::data(json!({"action": "layout", "value": layout})))?;
        let mut build_samples = Vec::with_capacity(60);
        for _ in 0..60 {
            let t0 = Instant::now();
            let rows = mail.build_list_rows()?;
            std::hint::black_box(rows.len());
            build_samples.push(t0.elapsed());
        }
        report(&format!("build_list_rows[{layout}]"), build_samples);

        mail.mark_list_dirty();
        mail.refresh_list_source()?;
        let published = mail.publish_data()?;
        let mut view_samples = Vec::with_capacity(60);
        let views_start = workspace.views_run();
        for i in 0..60u64 {
            let mut frame = published.clone();
            if let Data::Map(ref mut map) = frame {
                map.insert("status".into(), Data::String(format!("Bench frame {i}")));
            }
            let before = workspace.views_run();
            let t0 = Instant::now();
            workspace.set_host("mail", frame);
            view_samples.push(t0.elapsed());
            assert!(
                workspace.views_run() > before,
                "benchmark sample {i} for {layout} must rerun the shell view"
            );
        }
        assert!(
            workspace.views_run() >= views_start + 60,
            "every timed sample for {layout} must execute view()"
        );
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        report(&format!("shell_view[{layout}]"), view_samples);
    }
    Ok(())
}
