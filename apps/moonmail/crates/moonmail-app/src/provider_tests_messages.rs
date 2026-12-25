use crate::provider::tests::*;

#[test]
fn column_edits_reject_stale_events_and_failed_saves_without_changing_navigation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    moonmail_store::seed_demo(&mut Archive::open(dir.path())?, &FileBlobs::new(dir.path()))?;
    let mut mail =
        Mail::new(dir.path().to_owned(), true).with_font_config(dir.path().join("ui/style.luau"));
    mail.initialize()?;
    let base = mail.snapshot()?["columns_key"].clone();
    let request =
        json!({"action":"columns_edit","base":base,"operation":"toggle","field":"sender"});
    let old_query = format!("{:?}", mail.query);
    let old_selected = mail.selected.as_ref().map(|detail| detail.summary.id);
    mail.handle(data(request.clone()))?;
    assert!(
        mail.handle(data(request)).is_err(),
        "old layout cannot toggle current state"
    );
    assert_eq!(format!("{:?}", mail.query), old_query);
    assert_eq!(
        mail.selected.as_ref().map(|detail| detail.summary.id),
        old_selected
    );
    let saved = mail.preferences.columns.clone();
    assert_eq!(crate::fonts::Preferences::load(dir.path())?.columns, saved);
    mail.handle(data(json!({"action":"settings_save","interface_family":".AppleSystemUIFont","list_family":"Menlo","font_size":"12","reader_family":"Helvetica","reader_size":"12"})))?;
    assert_eq!(
        mail.preferences.columns, saved,
        "other settings preserve column preferences"
    );
    std::fs::remove_file(dir.path().join("preferences.json"))?;
    std::fs::create_dir(dir.path().join("preferences.json"))?;
    assert!(mail.handle(data(json!({"action":"columns_edit","base":mail.snapshot()?["columns_key"],"operation":"reset"}))).is_err());
    assert_eq!(
        mail.preferences.columns, saved,
        "failed disk publication keeps current layout"
    );
    Ok(())
}

#[test]
fn subject_truncates_and_columns_resize_with_adaptive_dates() -> Result<()> {
    use moonframe::moonframe_core::{Cursor, Node};

    fn walk<'a>(node: &'a Node, visit: &mut impl FnMut(&'a Node)) {
        visit(node);
        match node {
            Node::Stack(stack) => {
                for child in &stack.children {
                    walk(child, visit);
                }
            },
            Node::Split(split) => {
                for pane in &split.panes {
                    for child in &pane.children {
                        walk(child, visit);
                    }
                }
            },
            Node::List(list) => {
                for row in &list.rows {
                    walk(row, visit);
                }
            },
            Node::Panel(panel) => {
                for child in &panel.children {
                    walk(child, visit);
                }
            },
            Node::Popover(popover) => {
                for child in &popover.anchor {
                    walk(child, visit);
                }
                walk(&popover.content, visit);
            },
            Node::Overlay(overlay) => {
                walk(&overlay.content, visit);
            },
            _ => {},
        }
    }

    fn collect_texts(node: &Node) -> Vec<String> {
        let mut texts = Vec::new();
        walk(node, &mut |n| {
            if let Node::Text(text) = n {
                texts.push(text.text.clone());
            }
        });
        texts
    }

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let long_subject = "Synthetic very long shipping logistics status update that must truncate cleanly instead of overflowing into the date column";
    let raw = format!(
        "From: Logistics Desk <desk@example.org>\r\n\
         To: You <you@example.com>\r\n\
         Date: Mon, 26 Oct 2026 08:44:00 +0000\r\n\
         Subject: {long_subject}\r\n\
         Message-ID: <long-subj-1@example.org>\r\n\r\n\
         Synthetic message body.\r\n"
    );
    let fixed_ts = 1_792_994_640i64; // 2026-10-26 08:44:00 UTC
    archive.ingest(
        &moonmail_mime::StalwartParser::default(),
        &FileBlobs::new(dir.path()),
        moonmail_store::IncomingMessage {
            account: "you@example.com",
            mailbox: inbox,
            origin: "synthetic-columns",
            epoch: 0,
            uid: Some(1),
            seen: true,
            starred: false,
            received_at: fixed_ts,
            raw: raw.as_bytes(),
        },
    )?;
    drop(archive);

    let mut mail =
        Mail::new(dir.path().to_owned(), true).with_font_config(dir.path().join("ui/style.luau"));
    mail.initialize()?;
    mail.handle(data(json!({"action":"layout","value":"mailmate"})))?;
    // Wait for background correspondence page if needed so both lists are populated.
    let initial_snapshot = mail.snapshot()?;
    let row0 = &initial_snapshot["rows"][0];
    let full_date = row0["date_fmt"]["full"]
        .as_str()
        .context("missing date_fmt.full")?
        .to_owned();
    let medium_date = row0["date_fmt"]["medium"]
        .as_str()
        .context("missing date_fmt.medium")?
        .to_owned();
    let short_date = row0["date_fmt"]["short"]
        .as_str()
        .context("missing date_fmt.short")?
        .to_owned();
    let compact_date = row0["date_fmt"]["compact"]
        .as_str()
        .context("missing date_fmt.compact")?
        .to_owned();
    let clock_time = row0["date_fmt"]["time"]
        .as_str()
        .context("missing date_fmt.time")?
        .to_owned();
    let initial_list_key = initial_snapshot["list_key"]
        .as_str()
        .context("missing list_key")?
        .to_owned();
    let base_key = initial_snapshot["columns_key"]
        .as_str()
        .context("missing columns_key")?
        .to_owned();

    let mut workspace = ui_workspace()?;
    workspace.set_host("mail", data(initial_snapshot.clone()));
    workspace.set_host("sync", data(json!({"syncing":false})));
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );

    // 1. Verify Subject cell is unsized flex_1 (width=None, height=None, grow=true, shrink=true)
    //    with truncate=true text, and resize handles expose col-resize cursor.
    let tree = workspace.shell().view().context("No shell view")?;
    let mut found_subject_cell = false;
    let mut found_col_resize_handle = false;
    let mut found_medium_date_split = false;
    walk(tree, &mut |node| {
        if let Node::Stack(stack) = node {
            if stack
                .pointer
                .as_ref()
                .is_some_and(|p| p.cursor == Some(Cursor::ColResize))
            {
                found_col_resize_handle = true;
            }
            if stack.children.len() == 1
                && let Node::Text(text) = &stack.children[0]
                && text.text == long_subject
            {
                found_subject_cell = true;
                assert!(text.truncate, "subject text must truncate");
                assert!(
                    stack.frame.grow && stack.frame.shrink,
                    "subject cell must grow and shrink"
                );
                assert_eq!(
                    stack.frame.width, None,
                    "subject cell must not have a fixed width"
                );
                assert_eq!(
                    stack.frame.height, None,
                    "subject cell must not set fixed height so Moonframe uses flex_1 instead of flex_shrink_0"
                );
            }
            if stack.frame.width == Some(156.0) {
                let texts = collect_texts(node);
                if texts == vec![medium_date.clone(), clock_time.clone()] {
                    found_medium_date_split = true;
                }
            }
        }
    });
    assert!(found_subject_cell, "expected rendered subject cell");
    assert!(
        found_col_resize_handle,
        "expected col-resize handle in table header"
    );
    assert!(
        found_medium_date_split,
        "default 156pt Date column should display medium date + aligned time"
    );

    // 2. Drag Date column wider (156 -> 226pt): live-adapts to full month + time, persists on up.
    workspace.take_outbox();
    workspace.send(
        "shell",
        "shell",
        data(json!({
            "col_resize": "date",
            "phase": "down",
            "button": "left",
            "clicks": 1,
            "start": 156,
            "sign": -1,
            "related": false,
            "base": base_key,
            "other_fixed": 220,
            "dx": 0.0
        })),
    );
    workspace.send(
        "shell",
        "shell",
        data(json!({
            "col_resize": "date",
            "phase": "move",
            "dx": -70.0
        })),
    );
    let wide_tree = workspace.shell().view().context("No shell view")?.clone();
    let mut found_full_date = false;
    walk(&wide_tree, &mut |node| {
        if let Node::Stack(stack) = node
            && stack.frame.width == Some(226.0)
            && collect_texts(node) == vec![full_date.clone(), clock_time.clone()]
        {
            found_full_date = true;
        }
    });
    assert!(
        found_full_date,
        "dragging Date column to 226pt should live-adapt to full month + time"
    );
    workspace.send(
        "shell",
        "shell",
        data(json!({
            "col_resize": "date",
            "phase": "up",
            "dx": -70.0
        })),
    );
    let outbox = workspace.take_outbox();
    assert_eq!(outbox.len(), 1, "mouse-up should emit columns_edit");
    assert_eq!(
        outbox[0].2.get("action").and_then(Data::as_str),
        Some("columns_edit")
    );
    assert_eq!(
        outbox[0].2.get("field").and_then(Data::as_str),
        Some("date")
    );
    assert_eq!(outbox[0].2.get("width").and_then(Data::as_i64), Some(226));

    // Apply persisted edit to provider and confirm list_key stays unchanged (no scroll reset).
    mail.handle(outbox[0].2.clone())?;
    assert_eq!(mail.preferences.columns.0[2].width, 226);
    let wide_snapshot = mail.snapshot()?;
    assert_eq!(
        wide_snapshot["list_key"].as_str(),
        Some(initial_list_key.as_str()),
        "resizing column width must not reset list_key / scroll position"
    );
    let wide_base = wide_snapshot["columns_key"]
        .as_str()
        .context("missing columns_key")?
        .to_owned();
    workspace.set_host("mail", data(wide_snapshot));

    // 3. Drag Date column narrow (226 -> 136pt) and ultra-compact (226 -> 80pt).
    workspace.send(
        "shell",
        "shell",
        data(json!({
            "col_resize": "date",
            "phase": "down",
            "button": "left",
            "clicks": 1,
            "start": 226,
            "sign": -1,
            "related": false,
            "base": wide_base,
            "other_fixed": 220,
            "dx": 0.0
        })),
    );
    workspace.send(
        "shell",
        "shell",
        data(json!({
            "col_resize": "date",
            "phase": "move",
            "dx": 90.0
        })),
    );
    let narrow_tree = workspace.shell().view().context("No shell view")?.clone();
    let mut found_short_date = false;
    walk(&narrow_tree, &mut |node| {
        if let Node::Stack(stack) = node
            && stack.frame.width == Some(136.0)
            && collect_texts(node) == vec![short_date.clone(), clock_time.clone()]
        {
            found_short_date = true;
        }
    });
    assert!(
        found_short_date,
        "dragging Date column to 136pt should adapt to numeric short date + time"
    );

    workspace.send(
        "shell",
        "shell",
        data(json!({
            "col_resize": "date",
            "phase": "move",
            "dx": 146.0
        })),
    );
    let compact_tree = workspace.shell().view().context("No shell view")?.clone();
    let mut found_compact_date = false;
    walk(&compact_tree, &mut |node| {
        if let Node::Stack(stack) = node
            && stack.frame.width == Some(80.0)
            && collect_texts(node) == vec![compact_date.clone()]
        {
            found_compact_date = true;
        }
    });
    assert!(
        found_compact_date,
        "dragging Date column to 80pt should adapt to compact date without time"
    );
    workspace.send(
        "shell",
        "shell",
        data(json!({
            "col_resize": "date",
            "phase": "up",
            "dx": 146.0
        })),
    );
    workspace.take_outbox();

    // 4. Double-clicking the Date divider resets to default 156pt.
    workspace.send(
        "shell",
        "shell",
        data(json!({
            "col_resize": "date",
            "phase": "down",
            "button": "left",
            "clicks": 2,
            "start": 80,
            "sign": -1,
            "related": false,
            "base": wide_base,
            "other_fixed": 220,
            "dx": 0.0
        })),
    );
    let reset_outbox = workspace.take_outbox();
    assert_eq!(reset_outbox.len(), 1);
    assert_eq!(
        reset_outbox[0].2.get("width").and_then(Data::as_i64),
        Some(156)
    );

    // 5. Correspondence Date column resizes cleanly in shell state.
    workspace.send(
        "shell",
        "shell",
        data(json!({
            "col_resize": "date",
            "phase": "down",
            "button": "left",
            "clicks": 1,
            "start": 106,
            "sign": -1,
            "related": true,
            "base": "",
            "other_fixed": 0,
            "dx": 0.0
        })),
    );
    workspace.send(
        "shell",
        "shell",
        data(json!({
            "col_resize": "date",
            "phase": "up",
            "dx": -60.0
        })),
    );
    assert!(
        workspace.problems().is_empty(),
        "no state persistence or Luau problems: {:?}",
        workspace.problems()
    );
    assert!(
        workspace.shell().view_diagnostics("shell").is_empty(),
        "no shell view diagnostics: {:?}",
        workspace.shell().view_diagnostics("shell")
    );
    Ok(())
}

#[test]
fn attachment_actions_copy_files_atomically_bind_drafts_and_export_without_overwrite() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let mut mail = Mail::new(dir.path().to_owned(), true);
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("you@example.com", "INBOX")?;
    let id = archive.ingest(
        &moonmail_mime::StalwartParser::default(),
        &FileBlobs::new(dir.path()),
        moonmail_store::IncomingMessage {
            account: "you@example.com",
            mailbox: inbox,
            origin: "attachment-fixture",
            epoch: 0,
            uid: None,
            seen: true,
            starred: false,
            received_at: 1,
            raw: include_bytes!("../../moonmail-mime/tests/fixtures/attachments.eml"),
        },
    )?;
    mail.index = Some(crate::local::open_index(dir.path(), &archive)?);
    mail.attach_test_archive(archive)?;
    mail.reader_dir = Some(tempfile::tempdir_in(dir.path())?);
    mail.select(id, true)?;
    mail.handle(data(json!({"action":"attachments","message":id})))?;
    assert_eq!(mail.attachments.len(), 4);
    let part = mail.attachments[0].id.clone();
    assert_eq!(mail.attachments[0].name, "sample.bin");
    let destination = dir.path().join("saved.bin");
    let save = json!({"action":"attachment_save","message":id,"part":part,"path":destination});
    mail.handle(data(save.clone()))?;
    assert_eq!(std::fs::read(&destination)?, [0, 1, 2, 3, 255, 254]);
    std::fs::write(&destination, b"existing user file")?;
    assert!(mail.handle(data(save.clone())).is_err());
    assert_eq!(std::fs::read(&destination)?, b"existing user file");
    mail.select(id, true)?;
    assert!(
        mail.handle(data(save)).is_err(),
        "stale panels must not act after changing selection"
    );

    mail.handle(data(json!({"action":"compose"})))?;
    let draft_id = mail.draft.as_ref().context("missing draft")?.id.clone();
    let source = dir.path().join("notes.txt");
    std::fs::write(&source, b"original attachment")?;
    mail.handle(data(
        json!({"action":"draft_attach","id":draft_id,"paths":[source]}),
    ))?;
    let attached = mail.draft.as_ref().context("missing draft")?.attachments[0].clone();
    assert_eq!(
        FileBlobs::attachments(dir.path()).get(&attached.blob)?,
        b"original attachment"
    );
    std::fs::write(&source, b"changed source")?;
    assert_eq!(
        FileBlobs::attachments(dir.path()).get(&attached.blob)?,
        b"original attachment"
    );
    assert!(mail.handle(data(json!({"action":"draft_attach","id":draft_id,"paths":[source,dir.path().join("missing")]}))).is_err());
    assert_eq!(
        mail.archive()?
            .draft(&draft_id)?
            .context("missing saved draft")?
            .attachments
            .len(),
        1
    );
    assert_eq!(
        mail.draft
            .as_ref()
            .context("missing draft")?
            .attachments
            .len(),
        1
    );
    mail.handle(data(
        json!({"action":"draft_attach","id":draft_id,"cancelled":true}),
    ))?;
    mail.handle(data(json!({"action":"compose"})))?;
    assert!(
        mail.handle(data(
            json!({"action":"draft_attach","id":draft_id,"paths":[source]})
        ))
        .is_err()
    );
    assert!(
        mail.handle(data(
            json!({"action":"draft_detach","id":draft_id,"part":attached.id})
        ))
        .is_err()
    );
    std::fs::remove_file(&source)?;
    mail.handle(data(json!({"action":"draft_open","id":draft_id})))?;
    assert_eq!(
        mail.draft
            .as_ref()
            .context("missing reopened draft")?
            .attachments
            .len(),
        1
    );
    mail.handle(data(
        json!({"action":"draft_detach","id":draft_id,"part":attached.id}),
    ))?;
    assert!(
        mail.archive()?
            .draft(&draft_id)?
            .context("missing saved draft")?
            .attachments
            .is_empty()
    );
    Ok(())
}

#[test]
fn checked_messages_move_atomically_and_role_overrides_drive_archive_action() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut mail = Mail::new(dir.path().to_owned(), true);
    let mut archive = Archive::open(dir.path())?;
    moonmail_store::seed_demo(&mut archive, &FileBlobs::new(dir.path()))?;
    let inbox = archive.role_mailbox("you@example.com", MailboxRole::Inbox)?;
    let archive_folder = archive.role_mailbox("you@example.com", MailboxRole::Archive)?;
    let custom = archive.mailbox("you@example.com", "Filed manually")?;
    mail.index = Some(crate::local::open_index(dir.path(), &archive)?);
    mail.attach_test_archive(archive)?;
    mail.handle(data(json!({"action":"folder","id":inbox})))?;
    let ids: Vec<_> = mail.page.rows.iter().take(2).map(|row| row.id).collect();
    for id in &ids {
        mail.handle(data(json!({"action":"toggle_selection","id":id})))?;
    }
    assert_eq!(mail.snapshot()?["checked_count"], 2);
    mail.handle(data(
        json!({"action":"folder_role","id":custom,"role":"archive"}),
    ))?;
    mail.handle(data(json!({"action":"archive_messages"})))?;
    assert_eq!(mail.snapshot()?["checked_count"], 0);
    let moved = mail
        .archive()?
        .page(
            &MailQuery {
                mailbox: Some(custom),
                ..Default::default()
            },
            10,
        )?
        .rows;
    assert_eq!(moved.len(), 2);
    assert!(moved.iter().all(|row| ids.contains(&row.id)));
    assert!(mail.page.rows.iter().all(|row| !ids.contains(&row.id)));
    assert_eq!(
        mail.archive()?
            .role_mailbox("you@example.com", MailboxRole::Archive)?,
        custom
    );
    mail.handle(data(
        json!({"action":"folder_role","id":custom,"role":"default"}),
    ))?;
    assert_eq!(
        mail.archive()?
            .role_mailbox("you@example.com", MailboxRole::Archive)?,
        archive_folder
    );
    let visible = mail.page.rows[0].id;
    mail.handle(data(json!({"action":"toggle_selection","id":visible})))?;
    mail.handle(data(json!({"action":"folder","id":custom})))?;
    assert!(
        mail.checked.is_empty(),
        "new scope must not silently retain hidden selections"
    );
    assert!(
        mail.handle(data(json!({"action":"toggle_selection","id":visible})))
            .is_err()
    );
    Ok(())
}

#[test]
fn active_search_refreshes_after_indexing_and_applies_live_flag_filters() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut mail = Mail::new(dir.path().to_owned(), true);
    let inbox = Archive::open(dir.path())?.mailbox("me@example.org", "INBOX")?;
    mail.initialize()?;
    mail.handle(data(json!({"action":"folder","id":inbox})))?;
    mail.handle(data(json!({"action":"search","value":"ccneedle"})))?;
    assert!(mail.page.rows.is_empty());
    let stored = moonmail_store::StoredMime::prepare(
        &moonmail_mime::StalwartParser::default(),
        &FileBlobs::new(dir.path()),
        b"From: Nickname <sender@example.org>\r\nTo: me@example.org\r\nCc: ccneedle@example.org\r\nSubject: Synthetic\r\n\r\nBody",
    )?;
    let id = mail.write_high("test_ingest", move |archive| {
        archive.ingest_stored_with_keywords(
            moonmail_store::IncomingMessage {
                account: "me@example.org",
                mailbox: inbox,
                origin: "synthetic",
                epoch: 1,
                uid: Some(1),
                seen: false,
                starred: false,
                received_at: 1,
                raw: stored,
            },
            &[],
        )
    })?;
    assert!(mail.index_pending()?);
    mail.refresh()?;
    assert_eq!(
        mail.page.rows[0].id, id,
        "active search includes newly indexed mail"
    );
    assert!(!mail.index_pending()?);
    mail.handle(data(json!({"action":"filter","value":"unread"})))?;
    assert_eq!(mail.page.rows.len(), 1);
    mail.write_high("test_set_flag", move |archive| {
        archive.set_flag(id, "seen", true)
    })?;
    mail.refresh()?;
    assert!(
        mail.page.rows.is_empty(),
        "flags are not frozen in the search set"
    );
    mail.handle(data(json!({"action":"filter","value":"all"})))?;
    mail.handle(data(json!({"action":"search","value":"Nickname"})))?;
    assert_eq!(mail.page.rows[0].id, id);
    mail.handle(data(json!({"action":"search","value":"missing"})))?;
    assert!(mail.page.rows.is_empty());
    mail.handle(data(json!({"action":"search","value":""})))?;
    assert_eq!(mail.page.rows[0].id, id);
    Ok(())
}

#[test]
fn reply_action_propagates_references_and_falls_back_to_in_reply_to() -> Result<()> {
    use moonmail_core::MimeParser;
    let parser = moonmail_mime::StalwartParser::default();
    for (uid, ancestry) in [
        (
            1,
            "References: <root@example.org> <ancestor@example.org>\r\nIn-Reply-To: <ancestor@example.org>\r\n",
        ),
        (2, "In-Reply-To: <root@example.org>\r\n"),
    ] {
        let dir = tempfile::tempdir()?;
        let mut mail = Mail::new(dir.path().to_owned(), true);
        let inbox = Archive::open(dir.path())?.mailbox("me@example.org", "INBOX")?;
        mail.initialize()?;
        let raw = format!(
            "From: sender@example.org\r\nTo: me@example.org\r\nCc: peer@example.org\r\nMessage-ID: <parent{uid}@example.org>\r\nSubject: Synthetic\r\n{ancestry}\r\nBody"
        );
        let stored = moonmail_store::StoredMime::prepare(
            &parser,
            &FileBlobs::new(dir.path()),
            raw.as_bytes(),
        )?;
        let origin = uid.to_string();
        let id = mail.write_high("test_ingest", move |archive| {
            archive.ingest_stored_with_keywords(
                moonmail_store::IncomingMessage {
                    account: "me@example.org",
                    mailbox: inbox,
                    origin: &origin,
                    epoch: 1,
                    uid: Some(uid),
                    seen: false,
                    starred: false,
                    received_at: 1,
                    raw: stored,
                },
                &[],
            )
        })?;
        mail.selected = Some(mail.archive()?.detail(id)?);
        mail.handle(data(
            json!({"action":if uid == 1 {"reply"} else {"reply_all"}}),
        ))?;
        let draft_id = mail.draft.as_ref().context("No reply draft")?.id.clone();
        mail.handle(data(
            json!({"action":"draft","id":draft_id,"field":"body","value":"Synthetic reply"}),
        ))?;
        let draft = mail
            .archive()?
            .latest_draft()?
            .context("missing reply draft")?;
        let expected = if uid == 1 {
            vec!["root@example.org", "ancestor@example.org"]
        } else {
            vec!["root@example.org"]
        };
        assert_eq!(draft.references, expected);
        let account = Account::fastmail("me@example.org")?;
        let (raw, recipients) = moonmail_network::prepare_message(&account, &draft)?;
        assert_eq!(
            recipients,
            if uid == 1 {
                vec!["sender@example.org"]
            } else {
                vec!["sender@example.org", "peer@example.org"]
            }
        );
        let parsed = parser.parse(&raw)?;
        let mut expected: Vec<String> = expected.into_iter().map(str::to_owned).collect();
        expected.push(format!("parent{uid}@example.org"));
        assert_eq!(parsed.references, expected);
    }
    Ok(())
}

#[test]
fn independent_drafts_reject_stale_events_and_failed_edits_preserve_saved_content() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut mail = Mail::new(dir.path().to_owned(), false);
    let archive = Archive::open(dir.path())?;
    mail.index = Some(crate::local::open_index(dir.path(), &archive)?);
    mail.attach_test_archive(archive)?;
    Account::fastmail("me@example.org")?.save(dir.path())?;
    mail.handle(data(json!({"action":"compose"})))?;
    let first = mail
        .draft
        .as_ref()
        .context("missing first draft")?
        .id
        .clone();
    mail.handle(data(
        json!({"action":"draft","id":first,"field":"body","value":"First body"}),
    ))?;
    mail.handle(data(json!({"action":"compose"})))?;
    let second = mail
        .draft
        .as_ref()
        .context("missing second draft")?
        .id
        .clone();
    assert_ne!(first, second);
    mail.handle(data(
        json!({"action":"draft","id":first,"field":"body","value":"Stale body"}),
    ))?;
    assert!(
        mail.draft
            .as_ref()
            .context("missing second")?
            .body
            .is_empty()
    );
    assert_eq!(
        mail.archive()?.draft(&first)?.context("lost first")?.body,
        "First body"
    );
    assert!(
        mail.handle(data(json!({"action":"queue","id":first})))
            .is_err()
    );
    assert!(mail.archive()?.outbox()?.is_empty());
    mail.handle(data(json!({"action":"draft_open","id":first})))?;
    // A failed disk write must not make the provider advertise unsaved content.
    Account::fastmail("other@example.org")?.save(dir.path())?;
    let connection = rusqlite::Connection::open(dir.path().join("archive.sqlite3"))?;
    connection.execute_batch("CREATE TRIGGER reject_edit BEFORE UPDATE ON drafts BEGIN SELECT RAISE(ABORT,'synthetic write failure'); END;")?;
    assert!(
        mail.handle(data(
            json!({"action":"draft","id":first,"field":"body","value":"Unsaved edit"})
        ))
        .is_err()
    );
    assert_eq!(
        mail.draft.as_ref().context("lost active")?.body,
        "First body"
    );
    assert!(
        mail.handle(data(
            json!({"action":"draft_account","id":first,"account":"other@example.org"})
        ))
        .is_err()
    );
    assert_eq!(
        mail.draft.as_ref().context("lost active")?.account,
        "me@example.org"
    );
    assert_eq!(
        mail.archive()?
            .draft(&first)?
            .context("lost saved")?
            .account,
        "me@example.org"
    );
    connection.execute_batch("DROP TRIGGER reject_edit;")?;
    mail.handle(data(
        json!({"action":"draft","id":first,"field":"recipients","value":"peer@example.org"}),
    ))?;
    Account::remove(dir.path(), "me@example.org")?;
    assert!(
        mail.handle(data(json!({"action":"queue","id":first})))
            .is_err()
    );
    assert!(mail.archive()?.outbox()?.is_empty());
    assert!(mail.job.is_none());
    mail.handle(data(json!({"action":"draft_discard","id":first})))?;
    mail.handle(data(
        json!({"action":"draft","id":first,"field":"body","value":"Resurrected"}),
    ))?;
    assert!(mail.draft.is_none());
    assert!(mail.archive()?.draft(&first)?.is_none());
    assert!(
        mail.handle(data(json!({"action":"draft_open","id":first})))
            .is_err()
    );
    assert!(mail.archive()?.draft(&second)?.is_some());
    for _ in 0..51 {
        mail.handle(data(json!({"action":"compose"})))?;
    }
    let snapshot = mail.snapshot()?;
    assert_eq!(snapshot["draft_count"], 52);
    assert_eq!(
        snapshot["drafts"]["rows"]
            .as_array()
            .context("missing rows")?
            .len(),
        50
    );
    mail.handle(data(json!({"action":"drafts_next"})))?;
    assert_eq!(
        mail.snapshot()?["drafts"]["rows"]
            .as_array()
            .context("missing next page")?
            .len(),
        2
    );
    mail.handle(data(json!({"action":"drafts_first"})))?;
    assert!(mail.draft_before.is_none());
    Ok(())
}

#[test]
fn queue_only_restoration_and_cancellation_preserve_other_drafts_without_network() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut mail = Mail::new(dir.path().to_owned(), true);
    let archive = Archive::open(dir.path())?;
    mail.index = Some(crate::local::open_index(dir.path(), &archive)?);
    mail.attach_test_archive(archive)?;
    mail.handle(data(json!({"action":"compose"})))?;
    let draft_id = mail.draft.as_ref().context("missing draft")?.id.clone();
    for (field, value) in [
        ("recipients", "Peer <peer@example.org>"),
        ("bcc", "hidden@example.org"),
        ("body", "Saved body"),
    ] {
        mail.handle(data(
            json!({"action":"draft","id":draft_id,"field":field,"value":value}),
        ))?;
    }
    let path = dir.path().join("file.txt");
    std::fs::write(&path, b"Saved attachment")?;
    mail.handle(data(
        json!({"action":"draft_attach","id":draft_id,"paths":[path]}),
    ))?;
    let expected = mail.draft.clone().context("missing draft")?;
    mail.handle(data(json!({"action":"queue_only","id":draft_id})))?;
    assert!(mail.draft.is_none() && mail.job.is_none());
    let item = mail.archive()?.outbox()?.remove(0);
    assert_eq!(item.state.as_str(), "queued");
    assert_eq!(item.recipients, ["peer@example.org", "hidden@example.org"]);
    mail.handle(data(json!({"action":"compose"})))?;
    let other = mail
        .draft
        .as_ref()
        .context("missing other draft")?
        .id
        .clone();
    mail.handle(data(json!({"action":"outbox_edit","id":item.id})))?;
    let restored = mail.draft.as_ref().context("missing restored draft")?;
    assert_ne!(restored.id, expected.id);
    assert_eq!(restored.body, expected.body);
    assert_eq!(restored.bcc, expected.bcc);
    assert_eq!(restored.attachments[0].blob, expected.attachments[0].blob);
    let restored_id = restored.id.clone();
    assert!(mail.archive()?.draft(&other)?.is_some());
    assert!(
        mail.handle(data(json!({"action":"outbox_edit","id":item.id})))
            .is_err()
    );
    mail.handle(data(json!({"action":"queue_only","id":restored_id})))?;
    let second = mail.archive()?.outbox()?.remove(0);
    mail.handle(data(json!({"action":"outbox_cancel","id":second.id})))?;
    assert_eq!(
        mail.archive()?.outbox_item(second.id)?.state.as_str(),
        "cancelled"
    );
    assert!(
        mail.handle(data(json!({"action":"outbox_retry","id":second.id})))
            .is_err()
    );
    assert!(mail.job.is_none());
    Ok(())
}
