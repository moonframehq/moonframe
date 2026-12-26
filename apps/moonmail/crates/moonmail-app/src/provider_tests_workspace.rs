use {crate::provider::tests::*, moonframe::ListSource};

#[test]
fn folder_spacing_updates_live_and_survives_other_settings_saves() -> Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("preferences.json"), r#"{"font_size":13}"#)?;
    let mut mail =
        Mail::new(dir.path().into(), true).with_font_config(dir.path().join("ui/style.luau"));
    mail.initialize()?;
    assert_eq!(mail.preferences.folder_row_height, 20);

    let mut workspace = bundled_workspace()?;
    for (step, expected) in [(-2, 20), (2, 22), (2, 24), (-2, 22)] {
        mail.handle(data(json!({"action":"folder_spacing","step":step})))?;
        let snapshot = mail.snapshot()?;
        assert_eq!(snapshot["preferences"]["folder_row_height"], expected);
        workspace.set_host("mail", data(snapshot));
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        let settings = workspace.slot("settings").context("No settings")?;
        assert!(format!("{:?}", settings.view()).contains(&format!("{expected} pt")));
    }
    mail.handle(data(json!({"action":"settings_save","interface_family":"Helvetica","list_family":"Menlo","font_size":"13","reader_family":"Helvetica","reader_size":"12"})))?;
    assert_eq!(
        crate::fonts::Preferences::load(dir.path())?.folder_row_height,
        22
    );
    Ok(())
}

#[test]
fn layout_switching_persists_validates_and_renders_all_three_modes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    moonmail_store::seed_demo(&mut Archive::open(dir.path())?, &FileBlobs::new(dir.path()))?;
    let mut mail =
        Mail::new(dir.path().to_owned(), true).with_font_config(dir.path().join("ui/style.luau"));
    mail.initialize()?;
    assert_eq!(mail.preferences.layout, crate::layout::Layout::Mail);
    assert!(
        mail.handle(data(json!({"action":"layout","value":"unknown"})))
            .is_err()
    );
    assert_eq!(mail.preferences.layout, crate::layout::Layout::Mail);

    let mut workspace = bundled_workspace()?;
    for (name, expected) in [
        ("mailmate", crate::layout::Layout::MailMate),
        ("mail", crate::layout::Layout::Mail),
        ("moonmail", crate::layout::Layout::Moonmail),
    ] {
        mail.handle(data(json!({"action":"layout","value":name})))?;
        assert_eq!(mail.preferences.layout, expected);
        assert_eq!(
            crate::fonts::Preferences::load(dir.path())?.layout,
            expected
        );
        workspace.set_host("mail", data(mail.snapshot()?));
        assert!(
            workspace.problems().is_empty(),
            "layout {name} problems: {:?}",
            workspace.problems()
        );
        // Mail and Calendar share each layout's navigation, including live badges.
        let markers = [
            "activity-bar-item",
            "activity-bar-count",
            "rail-btn",
            "sidebar-footer",
        ];
        let navigation = |workspace: &Workspace| -> Result<_> {
            let shell = workspace.shell();
            let tree = format!(
                "{:?}",
                shell.view().context("Missing shell")?.snapshot().tree
            );
            Ok(markers.map(|class| tree.matches(class).count()))
        };
        let mail_navigation = navigation(&workspace)?;
        assert!(mail_navigation.iter().any(|n| *n > 0));
        workspace.send("shell", "shell", "calendars".into());
        assert_eq!(
            navigation(&workspace)?,
            mail_navigation,
            "{name} calendar navigation"
        );
        workspace.send("shell", "shell", "mail".into());
    }
    mail.handle(data(json!({"action":"settings_save","interface_family":".AppleSystemUIFont","list_family":"Menlo","font_size":"12","reader_family":"Helvetica","reader_size":"12"})))?;
    assert_eq!(
        mail.preferences.layout,
        crate::layout::Layout::Moonmail,
        "other settings preserve chosen layout"
    );
    for (name, position, marker) in [
        (
            "top",
            crate::layout::ListPosition::Top,
            "mail-table-heading",
        ),
        (
            "left",
            crate::layout::ListPosition::Left,
            "mail-list-header",
        ),
    ] {
        mail.handle(data(json!({"action":"list_position","value":name})))?;
        let saved = crate::fonts::Preferences::load(dir.path())?;
        assert_eq!(saved.list_position, position);
        assert_eq!(saved.layout, crate::layout::Layout::Moonmail);
        workspace.set_host("mail", data(mail.snapshot()?));
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        let shell_tree = format!(
            "{:?}",
            workspace
                .shell()
                .view()
                .context("Missing shell")?
                .snapshot()
                .tree
        );
        assert!(
            shell_tree.contains("mail-layout-switch-moonmail"),
            "toolbar layout switcher missing in {name} mode"
        );
        assert!(
            shell_tree.contains(marker),
            "expected {marker} in {name} mode"
        );
    }
    assert!(
        mail.handle(data(json!({"action":"list_position","value":"bottom"})))
            .is_err()
    );
    assert_eq!(
        mail.preferences.list_position,
        crate::layout::ListPosition::Left
    );
    mail.handle(data(json!({"action":"list_position","value":"toggle"})))?;
    assert_eq!(
        mail.preferences.list_position,
        crate::layout::ListPosition::Top
    );
    assert_eq!(mail.status, "Message list on top");
    mail.handle(data(json!({"action":"list_position","value":"toggle"})))?;
    assert_eq!(
        mail.preferences.list_position,
        crate::layout::ListPosition::Left
    );
    assert_eq!(mail.status, "Message list on left");
    mail.handle(data(json!({"action":"settings_save","interface_family":".AppleSystemUIFont","list_family":"Menlo","font_size":"12","reader_family":"Helvetica","reader_size":"12","layout":"mailmate"})))?;
    assert_eq!(
        mail.preferences.list_position,
        crate::layout::ListPosition::Left
    );
    assert_eq!(mail.preferences.layout, crate::layout::Layout::MailMate);
    // Restore Defaults resets list_position when passed explicitly.
    mail.handle(data(json!({"action":"settings_save","interface_family":".AppleSystemUIFont","list_family":"Menlo","font_size":"12","reader_family":"Helvetica","reader_size":"12","layout":"mail","list_position":"automatic"})))?;
    assert_eq!(
        mail.preferences.list_position,
        crate::layout::ListPosition::Automatic
    );
    assert_eq!(
        crate::fonts::Preferences::load(dir.path())?.list_position,
        crate::layout::ListPosition::Automatic
    );
    // Verify the Settings mod renders the visual list layout chooser cleanly.
    workspace.set_host("mail", data(mail.snapshot()?));
    let settings_tree = format!(
        "{:?}",
        workspace
            .slot("settings")
            .context("Missing settings slot")?
            .view()
            .context("Missing settings view")?
            .snapshot()
            .tree
    );
    assert!(
        settings_tree.contains("mm-layout-choice"),
        "Settings Appearance should render visual layout chooser"
    );
    assert!(
        workspace.problems().is_empty(),
        "settings problems: {:?}",
        workspace.problems()
    );
    Ok(())
}

#[test]
fn zen_layout_renders_tray_reader_correspondence_and_overlays() -> Result<()> {
    let dir = tempfile::tempdir()?;
    moonmail_store::seed_demo(&mut Archive::open(dir.path())?, &FileBlobs::new(dir.path()))?;
    let mut mail =
        Mail::new(dir.path().to_owned(), true).with_font_config(dir.path().join("ui/style.luau"));
    mail.initialize()?;
    mail.handle(data(json!({"action":"layout","value":"zen"})))?;
    assert_eq!(mail.preferences.layout, crate::layout::Layout::Zen);
    assert_eq!(
        crate::fonts::Preferences::load(dir.path())?.layout,
        crate::layout::Layout::Zen
    );

    let mut workspace = bundled_workspace()?;
    workspace.set_host("mail", data(mail.snapshot()?));
    assert!(
        workspace.problems().is_empty(),
        "zen initial problems: {:?}",
        workspace.problems()
    );
    let tree_of = |workspace: &Workspace| -> Result<String> {
        Ok(format!(
            "{:?}",
            workspace
                .shell()
                .view()
                .context("Missing shell")?
                .snapshot()
                .tree
        ))
    };

    // Inbox view: single rounded tray, recessed Split well, floating bottom dock, no classic status bar.
    let list_tree = tree_of(&workspace)?;
    assert!(list_tree.contains("zen-window"), "missing zen-window");
    assert!(list_tree.contains("zen-tray"), "missing zen-tray");
    assert!(list_tree.contains("zen-well"), "missing zen-well");
    assert!(list_tree.contains("zen-dock"), "missing zen-dock");
    assert!(
        !list_tree.contains("zen-reader-bar"),
        "reader should not show before opening a message"
    );

    // Clicking a Zen row transitions in place to the editorial reader and hides the floating dock.
    let first_id = mail
        .page
        .rows
        .first()
        .context("demo archive should have rows")?
        .id
        .0;
    workspace.send(
        "shell",
        "shell",
        data(json!({"zen_row_click": first_id, "phase": "down", "button": "left"})),
    );
    let reader_tree = tree_of(&workspace)?;
    assert!(
        workspace.problems().is_empty(),
        "zen reader problems: {:?}",
        workspace.problems()
    );
    assert!(
        reader_tree.contains("zen-reader-bar"),
        "missing zen-reader-bar after opening row"
    );
    assert!(
        !reader_tree.contains("zen-dock"),
        "floating dock should hide while reading"
    );

    // Toggle on-demand Correspondence drawer, then return to list and test Folders & ⌘K overlays.
    workspace.send("shell", "shell", "zen-correspondence".into());
    assert!(tree_of(&workspace)?.contains("zen-corr-drawer"));
    workspace.send("shell", "shell", "zen-back".into());
    assert!(tree_of(&workspace)?.contains("zen-dock"));

    // ⌥⌘S (toggle-sidebar) opens Folders in Zen; ⌘F (focus-search) opens the Command Palette.
    workspace.send("shell", "shell", "toggle-sidebar".into());
    assert!(tree_of(&workspace)?.contains("zen-sheet"));
    workspace.send("shell", "shell", "focus-search".into());
    workspace.send(
        "shell",
        "shell",
        data(json!({"msg": "query", "value": "quarterly"})),
    );
    fn find_palette_overlay(
        node: &moonframe::moonframe_core::Node,
    ) -> Option<&moonframe::moonframe_core::Overlay> {
        use moonframe::moonframe_core::Node;
        match node {
            Node::Overlay(overlay)
                if overlay.open && overlay.look.class.iter().any(|c| c == "zen-palette") =>
            {
                Some(overlay)
            },
            Node::Overlay(overlay) => find_palette_overlay(&overlay.content),
            Node::Stack(stack) => stack.children.iter().find_map(find_palette_overlay),
            Node::Panel(panel) => panel.children.iter().find_map(find_palette_overlay),
            Node::Split(split) => split
                .panes
                .iter()
                .flat_map(|p| &p.children)
                .find_map(find_palette_overlay),
            Node::Popover(popover) => popover
                .anchor
                .iter()
                .find_map(find_palette_overlay)
                .or_else(|| find_palette_overlay(&popover.content)),
            _ => None,
        }
    }

    let shell_view = workspace.shell().view().context("Missing shell")?;
    let palette = find_palette_overlay(shell_view).context("Missing open zen-palette overlay")?;
    assert_eq!(palette.place, moonframe::moonframe_core::Placement::Top);
    assert_eq!(palette.width, Some(560.0));
    let moonframe::moonframe_core::Node::Stack(content) = palette.content.as_ref() else {
        anyhow::bail!("palette overlay content must be a column stack");
    };
    assert!(
        !content.look.class.iter().any(|c| c == "zen-palette"),
        "palette content must not nest a duplicate .zen-palette card inside ui.overlay"
    );
    assert_eq!(
        content.look.style.margin.top, None,
        "palette content must rely on ui.overlay place=top rather than an inner 72pt margin"
    );
    let Some(moonframe::moonframe_core::Node::Stack(results)) = content.children.get(1) else {
        anyhow::bail!("palette content missing results column");
    };
    assert_eq!(
        results.look.style.height,
        Some(49.0),
        "filtered palette with one search row should hug its content instead of reserving 300pt"
    );
    let results_debug = format!("{results:?}");
    assert!(
        results_debug.contains("Search all messages for “quarterly”")
            && results_debug.contains("\"value\": String(\"quarterly\")")
            && results_debug.contains("\"scope\": String(\"all\")"),
        "palette search row must preserve query value and all-message scope"
    );
    workspace.send("shell", "shell", "zen-close-overlays".into());

    // Unsubscribe action in Zen reader opens the confirmation notice.
    let mut unsub_snap = mail.snapshot()?;
    unsub_snap["unsubscribe"] = json!({"available": true, "web": true, "mail": false, "one_click": false, "host": "lists.example.org", "running": false, "status": ""});
    workspace.set_host("mail", data(unsub_snap));
    workspace.send(
        "shell",
        "shell",
        data(json!({"zen_row_click": first_id, "phase": "down", "button": "left"})),
    );
    let reader_unsub = tree_of(&workspace)?;
    assert!(
        reader_unsub.contains("Unsubscribe…"),
        "Zen reader missing Unsubscribe trigger"
    );
    workspace.send(
        "shell",
        "shell",
        data(json!({"unsubscribe_prompt": first_id})),
    );
    assert!(
        tree_of(&workspace)?.contains("Unsubscribe from this list"),
        "Zen reader did not open unsubscribe confirmation row"
    );
    workspace.send("shell", "shell", "zen-back".into());

    // Thread pager in Zen keeps both First (thread_first) and Next 100 (thread_next).
    let mut pager_snap = mail.snapshot()?;
    pager_snap["rows"] = json!([
        {"id": 9001, "thread_pager": true, "thread_more": true, "thread_cursor": 42}
    ]);
    pager_snap["list_key"] = json!("zen-pager-test");
    workspace.set_host("mail", data(pager_snap));
    let pager_list = format!(
        "{:?}",
        workspace
            .list("shell", "zen-rows-zen-pager-test")
            .context("missing zen pager list")?
            .rows
    );
    assert!(
        pager_list.contains("thread_first") && pager_list.contains("thread_next"),
        "Zen thread pager must offer both First and Next controls"
    );

    // Outbox in Zen: clicking an outgoing row transitions to the Outbox reader with actions.
    let blobs = FileBlobs::new(dir.path());
    let frozen = blobs.put(
        b"From: you@example.com\r\nTo: peer@example.org\r\nSubject: Queued note\r\n\r\nQueued body",
    )?;
    let queued_id = mail.write_high("zen_outbox_test", move |archive| {
        archive.queue(
            &Draft {
                id: "zen-outbox-1".into(),
                subject: "Queued note".into(),
                ..Default::default()
            },
            "you@example.com",
            &frozen,
            &["peer@example.org".into()],
        )
    })?;
    mail.handle(data(json!({"action":"outbox_open"})))?;
    workspace.set_host("mail", data(mail.snapshot()?));
    workspace.send("shell", "shell", "outbox".into());
    workspace.take_outbox();
    workspace.send(
        "shell",
        "shell",
        data(json!({"zen_outbox_click": queued_id, "phase": "down", "button": "left"})),
    );
    assert!(
        workspace
            .take_outbox()
            .iter()
            .any(|(_, _, msg)| msg.get("action").and_then(Data::as_str) == Some("outbox_select")),
        "clicking a Zen outbox row must send outbox_select"
    );
    let outbox_reader = tree_of(&workspace)?;
    assert!(
        outbox_reader.contains("Send queued message") && outbox_reader.contains("Cancel"),
        "Zen outbox reader must expose Outbox actions"
    );
    workspace.send("shell", "shell", "zen-back".into());
    assert!(tree_of(&workspace)?.contains("zen-dock"));

    // Command Palette also renders in Classic layouts, and non-Zen layouts skip snippet copies.
    mail.handle(data(json!({"action":"layout","value":"mail"})))?;
    mail.refresh_list_source()?;
    assert!(
        mail.list_source.field(0, "snippet").is_none(),
        "non-Zen list source should not allocate snippet copies"
    );
    workspace.set_host("mail", data(mail.snapshot()?));
    workspace.send("shell", "shell", data(json!({"msg": "query", "value": ""})));
    workspace.send("shell", "shell", "zen-palette".into());
    let classic_palette = find_palette_overlay(workspace.shell().view().context("Missing shell")?)
        .context("Command Palette must render outside Zen layout")?;
    let moonframe::moonframe_core::Node::Stack(classic_content) = classic_palette.content.as_ref()
    else {
        anyhow::bail!("classic palette content must be a column stack");
    };
    let Some(moonframe::moonframe_core::Node::Stack(classic_results)) =
        classic_content.children.get(1)
    else {
        anyhow::bail!("classic palette missing results column");
    };
    assert_eq!(
        classic_results.look.style.height,
        Some(300.0),
        "unfiltered palette should cap its scrollable results column at 300pt"
    );
    mail.handle(data(json!({"action":"layout","value":"zen"})))?;
    mail.refresh_list_source()?;
    assert!(
        mail.list_source.field(0, "snippet").is_some(),
        "switching to Zen must refresh list source with snippets"
    );
    assert!(
        workspace.problems().is_empty(),
        "zen final problems: {:?}",
        workspace.problems()
    );
    Ok(())
}

#[test]
fn connect_live_maildir_from_picker_and_resume_on_launch() -> Result<()> {
    let store = tempfile::tempdir()?;
    let tree = tempfile::tempdir()?;
    for name in ["cur", "new", "tmp"] {
        std::fs::create_dir(tree.path().join(name))?;
    }
    std::fs::write(
        tree.path().join("new/synthetic"),
        b"Subject: Shared mailbox\r\n\r\nSynthetic message",
    )?;
    let mut mail = Mail::new(store.path().into(), false);
    mail.initialize()?;
    mail.handle(data(
        json!({"action":"maildir_attach","paths":[tree.path()]}),
    ))?;
    let timeout = std::time::Duration::from_secs(20);
    match mail
        .job
        .take()
        .context("attach job")?
        .recv_timeout(timeout)?
    {
        Event::Done(Ok(())) => {},
        _ => bail!("Maildir attachment failed"),
    }
    drop(mail);
    let mut mail = Mail::new(store.path().into(), false);
    mail.initialize()?;
    let wait = |mail: &Mail| -> Result<()> {
        mail.maildir
            .as_ref()
            .context("Maildir worker")?
            .events
            .recv_timeout(timeout)?
            .map_err(anyhow::Error::msg)
    };
    wait(&mail)?;
    mail.refresh()?;
    let id = mail.page.rows.first().context("live row")?.id;
    mail.handle(data(json!({"action":"select","id":id})))?;
    mail.handle(data(json!({"action":"star"})))?;
    wait(&mail)?;
    let sep = crate::live_maildir::FLAG_SEPARATOR;
    assert!(tree.path().join(format!("cur/synthetic{sep}FS")).exists());
    assert!(mail.archive()?.detail(id)?.summary.starred);
    Ok(())
}

#[test]
fn unified_inbox_switches_between_accounts_and_files_each_messages_inbox_occurrence() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let personal = archive.mailbox("personal@example.test", "inBox")?;
    let work = archive.mailbox("work@example.test", "Incoming")?;
    archive.mailbox_server_role(work, Some(MailboxRole::Inbox))?;
    let filed = archive.mailbox("work@example.test", "Archive")?;
    archive.set_mailbox_role(filed, Some(MailboxRole::Archive))?;
    let project = archive.mailbox("work@example.test", "Project")?;
    let mut ids = Vec::new();
    for (account, mailbox, subject) in [
        ("personal@example.test", personal, "Weekend"),
        ("work@example.test", work, "Review"),
        ("work@example.test", filed, "Old review"),
    ] {
        let raw = format!("From: a@example.test\r\nSubject: {subject}\r\n\r\nbody");
        ids.push(archive.ingest(
            &moonmail_mime::StalwartParser::default(),
            &blobs,
            moonmail_store::IncomingMessage {
                account,
                mailbox,
                origin: subject,
                epoch: 0,
                uid: None,
                seen: false,
                starred: false,
                received_at: 0,
                raw: raw.as_bytes(),
            },
        )?);
    }
    archive.queue_copies(
        &ids[1..2],
        Some(work),
        moonmail_store::MoveTarget::Folder(project),
    )?;
    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.index = Some(crate::local::open_index(dir.path(), &archive)?);
    mail.attach_test_archive(archive)?;
    mail.handle(data(json!({"action":"inbox"})))?;
    let snapshot = mail.snapshot()?;
    assert_eq!(snapshot["unified_inbox"], true);
    assert_eq!(snapshot["inbox_unread"], 2);
    let merged: HashSet<_> = mail.page.rows.iter().map(|row| row.id).collect();
    assert_eq!(merged, ids[..2].iter().copied().collect());

    // The label is independently actionable even when the branch is expanded.
    let mut workspace = ui_workspace()?;
    workspace.set_host("mail", data(snapshot));
    workspace.send(
        "shell",
        "shell",
        data(json!({"folder_toggle":"role:INBOX"})),
    );
    assert!(
        workspace
            .take_outbox()
            .iter()
            .all(|(target, ..)| target != "mail")
    );
    workspace.send("shell", "shell", data(json!({"action":"inbox"})));
    assert!(
        workspace
            .take_outbox()
            .iter()
            .any(|(target, _, msg)| target == "mail"
                && msg.get("action").and_then(Data::as_str) == Some("inbox"))
    );

    mail.handle(data(json!({"action":"folder","id":personal})))?;
    assert!(!mail.query.unified_inbox);
    assert_eq!(mail.page.rows.len(), 1);
    assert_eq!(mail.page.rows[0].id, ids[0]);
    mail.handle(data(json!({"action":"inbox"})))?;
    mail.checked.insert(ids[1]);
    mail.handle(data(json!({"action":"archive_messages"})))?;
    assert_eq!(mail.page.rows.len(), 1);
    assert_eq!(mail.page.rows[0].id, ids[0]);
    assert_eq!(mail.archive()?.unified_inbox_unread()?, 1);
    mail.handle(data(json!({"action":"folder","id":project})))?;
    assert_eq!(mail.page.rows[0].id, ids[1]);
    mail.handle(data(json!({"action":"folder","id":0})))?;
    assert!(!mail.query.unified_inbox);
    assert_eq!(mail.page.rows.len(), 3);
    Ok(())
}

#[test]
fn an_account_root_shows_only_that_accounts_mail() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut mail = Mail::new(dir.path().to_owned(), true);
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    moonmail_store::seed_demo(&mut archive, &blobs)?;
    let raw = b"From: a@example.test\r\nSubject: Mirrored only\r\n\r\nbody";
    for account in ["msgvault you@example.com", "you@example.com"] {
        let mailbox = archive.mailbox(account, "INBOX")?;
        archive.ingest(
            &moonmail_mime::StalwartParser::default(),
            &blobs,
            moonmail_store::IncomingMessage {
                account,
                mailbox,
                origin: "duplicate",
                epoch: 0,
                uid: None,
                seen: false,
                starred: false,
                received_at: 0,
                raw,
            },
        )?;
    }
    mail.index = Some(crate::local::open_index(dir.path(), &archive)?);
    mail.attach_test_archive(archive)?;
    mail.handle(data(
        json!({"action":"account","account":"msgvault you@example.com"}),
    ))?;
    assert_eq!(mail.snapshot()?["account"], "msgvault you@example.com");
    assert_eq!(mail.page.rows.len(), 1);
    assert_eq!(mail.page.rows[0].subject, "Mirrored only");
    mail.handle(data(json!({"action":"folder","id":0})))?;
    assert!(mail.snapshot()?["account"].is_null());
    assert!(mail.page.rows.len() > 1);
    assert!(
        mail.handle(data(
            json!({"action":"account","account":"gone@example.test"})
        ))
        .is_err()
    );
    Ok(())
}

#[test]
fn scramble_masks_rendered_mail_and_restores_the_original_view() -> Result<()> {
    let dir = tempfile::tempdir()?;
    moonmail_store::seed_demo(&mut Archive::open(dir.path())?, &FileBlobs::new(dir.path()))?;
    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    mail.preferences.reader_renderer = crate::reader_backend::Renderer::Webkit;
    mail.rebuild_reader()?;
    let mut workspace = ui_workspace()?;
    let toggle = || data(json!({"action":"toggle_scramble"}));
    for layout in ["mail", "mailmate", "moonmail"] {
        mail.handle(data(json!({"action":"layout","value":layout})))?;
        mail.preferences.reader_renderer = if layout == "mailmate" {
            crate::reader_backend::Renderer::Native
        } else {
            crate::reader_backend::Renderer::Webkit
        };
        mail.rebuild_reader()?;
        for enabled in [false, true, false] {
            if mail.scrambled != enabled {
                mail.handle(toggle())?;
            }
            let mut snapshot = mail.snapshot()?;
            snapshot["selected"]["summary"]["address"] = json!("private@hidden.test");
            snapshot["selected"]["summary"]["subject"] = json!("Private selected subject");
            snapshot["reader_selected"]["summary"]["address"] = json!("private@hidden.test");
            snapshot["reader_selected"]["summary"]["subject"] = json!("Private selected subject");
            snapshot["rows"][0]["subject"] = json!("Private list subject");
            snapshot["status"] = json!("Private sync status");
            snapshot["draft"] = json!({"id":"demo","recipients":"Private recipient","subject":"Private draft","body":"Private body","account":"private@example.test","cc":"","bcc":"","reply_id":""});
            workspace.set_host("mail", data(snapshot));
            assert!(
                workspace.problems().is_empty(),
                "{:?}",
                workspace.problems()
            );
            let shell = format!("{:?}", workspace.shell().view().context("missing shell")?);
            assert_eq!(shell.contains("Nela soren,"), enabled);
            assert_eq!(shell.contains("@example.invalid"), enabled);
            assert_eq!(shell.contains("private@hidden.test"), !enabled);
            assert!(!shell.contains("•••"));
            for (slot, secret) in [
                (workspace.shell(), "Private selected subject"),
                (
                    workspace.slot("mail-composer").context("composer")?,
                    "Private body",
                ),
                (workspace.slot("settings").context("settings")?, ""),
            ] {
                let tree = format!("{:?}", slot.view().context("missing view")?);
                assert_eq!(tree.contains("Scramble Mode"), enabled);
                if !secret.is_empty() {
                    assert_eq!(tree.contains(secret), !enabled);
                }
                if enabled {
                    assert!(!tree.contains("Private"));
                    assert!(!tree.contains("message-reader"));
                    assert!(!tree.contains("private@example.test"));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn outbox_browses_frozen_messages_without_touching_the_inbox_selection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let blobs = FileBlobs::new(dir.path());
    moonmail_store::seed_demo(&mut Archive::open(dir.path())?, &blobs)?;
    let mut mail = Mail::new(dir.path().into(), true);
    mail.initialize()?;
    let inbox_anchor = mail.anchor;
    mail.handle(data(json!({"action":"outbox_open"})))?;
    assert!(mail.outbox_reader.id.is_none());

    let frozen = blobs.put(b"From: you@example.com\r\nTo: peer@example.org\r\nSubject: Review\r\n\r\nFrozen review body")?;
    let mut ids = Vec::new();
    for number in 0..51 {
        let blob = if number == 1 {
            "missing".to_owned()
        } else {
            frozen.clone()
        };
        ids.push(mail.write_high("test_queue", move |archive| {
            archive.queue(
                &Draft {
                    id: format!("outbox-{number}"),
                    subject: format!("Review {number}"),
                    ..Default::default()
                },
                "you@example.com",
                &blob,
                &["peer@example.org".into()],
            )
        })?);
    }
    mail.preferences.reader_renderer = crate::reader_backend::Renderer::Webkit;
    mail.rebuild_reader()?;
    mail.handle(data(json!({"action":"outbox_open"})))?;
    let snapshot = mail.snapshot()?;
    let preview = &snapshot["outbox_reader"];
    assert_eq!(preview["id"], ids[50]);
    let rendered = match mail.preferences.reader_renderer {
        crate::reader_backend::Renderer::Webkit => {
            let url = url::Url::parse(preview["url"].as_str().context("Missing Outbox URL")?)?;
            let path = url
                .to_file_path()
                .map_err(|_| anyhow::anyhow!("Invalid URL"))?;
            std::fs::read_to_string(path)?
        },
        crate::reader_backend::Renderer::Native => mail
            .outbox_reader
            .document_html()
            .context("Missing native Outbox document")?,
    };
    assert!(rendered.contains("Frozen review body"));
    assert!(!snapshot.to_string().contains("Frozen review body"));
    mail.handle(data(json!({"action":"outbox_select","id":ids[1]})))?;
    let stale = mail.snapshot()?;
    assert_eq!(stale["outbox_reader"]["id"], ids[1]);
    assert_eq!(stale["outbox_reader"]["unavailable"], true);
    assert_eq!(stale["outbox_reader"]["url"], "");
    assert!(mail.outbox_reader.document_html().is_none());

    mail.handle(data(json!({"action":"outbox_move","value":"down"})))?;
    assert_eq!(mail.outbox_reader.id, Some(ids[0]));
    assert_eq!(mail.snapshot()?["outbox_previous"], true);
    mail.handle(data(json!({"action":"outbox_move","value":"up"})))?;
    assert_eq!(mail.outbox_reader.id, Some(ids[1]));
    assert_eq!(mail.snapshot()?["outbox_previous"], false);
    assert_eq!(mail.anchor, inbox_anchor);
    assert!(
        mail.archive()?
            .outbox()?
            .iter()
            .all(|row| row.state.as_str() == "queued")
    );

    let mut workspace = bundled_workspace()?;
    workspace.set_host("mail", data(mail.snapshot()?));
    workspace.send("shell", "shell", "outbox".into());
    workspace.take_outbox();
    workspace.send("shell", "shell", data(json!({"action":"archive_messages"})));
    assert!(workspace.take_outbox().is_empty());
    workspace.send(
        "shell",
        "shell",
        data(json!({"action":"move","value":"down"})),
    );
    assert!(
        workspace
            .take_outbox()
            .iter()
            .any(|(_, _, msg)| msg.get("action").and_then(Data::as_str) == Some("outbox_move"))
    );
    workspace.send("shell", "shell", "mail".into());
    workspace.take_outbox();
    workspace.send("shell", "shell", data(json!({"action":"archive_messages"})));
    assert!(workspace.take_outbox().iter().any(|(_,_,msg)| msg.get("action").and_then(Data::as_str)==Some("archive_messages")));
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    Ok(())
}

#[test]
fn activity_bar_and_operations_table_shell_behavior() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    moonmail_store::seed_demo(&mut archive, &FileBlobs::new(dir.path()))?;
    let inbox = archive
        .mailboxes()?
        .into_iter()
        .find(|m| m.name == "INBOX")
        .context("demo INBOX")?
        .id;
    let trash = archive
        .mailboxes()?
        .into_iter()
        .find(|m| m.name == "Trash")
        .context("demo Trash")?
        .id;
    let messages = archive.page(
        &MailQuery {
            mailbox: Some(inbox),
            ..Default::default()
        },
        10,
    )?;
    let first = messages.rows[0].id;
    let second = messages.rows[1].id;
    drop(archive);

    let db = rusqlite::Connection::open(dir.path().join("archive.sqlite3"))?;
    db.execute(
        "INSERT INTO move_operations(message_id,source_id,destination_id,epoch,uid,state,detail) VALUES (?1,?2,?3,7,11,'failed','Destination folder disappeared')",
        rusqlite::params![first.0 as i64, inbox, trash],
    )?;
    db.execute(
        "INSERT INTO move_operations(message_id,source_id,destination_id,epoch,uid,state,detail) VALUES (?1,?2,?3,7,12,'queued','')",
        rusqlite::params![second.0 as i64, inbox, trash],
    )?;
    db.execute(
        "INSERT INTO keyword_operations(mailbox_id,epoch,uid,keyword,value,state,detail) VALUES (?1,7,11,'$label1',1,'blocked','Server rejected keyword')",
        [inbox],
    )?;
    drop(db);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    let snapshot = mail.snapshot()?;
    assert_eq!(snapshot["unresolved_operations"], 3);
    assert_eq!(
        snapshot["all_keyword_operations"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        snapshot["all_keyword_operations"][0]["account"],
        "you@example.com"
    );

    let mut workspace = bundled_workspace()?;
    workspace.set_host("mail", data(snapshot));

    // Saved searches screen is removed; "searches" does not change pane.
    workspace.send("shell", "shell", "searches".into());
    let mail_tree = format!("{:?}", workspace.slot("shell").context("No shell")?.view());
    assert!(!mail_tree.contains("Saved Searches"));
    assert!(mail_tree.contains("Contacts"));
    assert!(mail_tree.contains("Drafts"));
    assert!(mail_tree.contains("Outbox"));

    // Operations screen renders unified table + right inspector.
    workspace.send("shell", "shell", "operations".into());
    let ops_tree = format!("{:?}", workspace.slot("shell").context("No shell")?.view());
    assert!(ops_tree.contains("Mail Operations"));
    assert!(ops_tree.contains("3 operations shown"));
    assert!(ops_tree.contains("Destination folder disappeared"));
    assert!(ops_tree.contains("Cancel failed operation"));
    assert!(ops_tree.contains("Server ID"));
    assert!(ops_tree.contains("Folder / Route"));
    assert!(ops_tree.contains("Account"));

    // Narrow table widths progressively hide secondary columns so Subject never collapses.
    workspace.send(
        "shell",
        "shell",
        data(json!({"ops_measure":true,"width":480,"height":600})),
    );
    let narrow_tree = format!("{:?}", workspace.slot("shell").context("No shell")?.view());
    assert!(narrow_tree.contains("Subject / Item"));
    assert!(!narrow_tree.contains("Folder / Route"));
    workspace.send(
        "shell",
        "shell",
        data(json!({"ops_measure":true,"width":640,"height":600})),
    );
    let medium_tree = format!("{:?}", workspace.slot("shell").context("No shell")?.view());
    assert!(medium_tree.contains("Folder / Route"));
    workspace.send(
        "shell",
        "shell",
        data(json!({"ops_measure":true,"width":900,"height":600})),
    );

    // Filtering, sorting, selection, and bulk cancel work cleanly.
    workspace.send("shell", "shell", data(json!({"ops_filter":"queued"})));
    let queued_tree = format!("{:?}", workspace.slot("shell").context("No shell")?.view());
    assert!(queued_tree.contains("1 operation shown"));

    workspace.send("shell", "shell", data(json!({"ops_filter":"all"})));
    workspace.send("shell", "shell", data(json!({"ops_sort":"subject"})));
    workspace.send("shell", "shell", data(json!({"ops_select":"keyword:1"})));
    let kw_tree = format!("{:?}", workspace.slot("shell").context("No shell")?.view());
    assert!(kw_tree.contains("Retry keyword edit"));
    assert!(kw_tree.contains("Discard local intent"));

    workspace.take_outbox();
    workspace.send(
        "shell",
        "shell",
        data(json!({"ops_bulk_cancel":[{"action":"cancel_move","id":1},{"action":"cancel_move","id":2}]})),
    );
    let cancels: Vec<_> = workspace
        .take_outbox()
        .into_iter()
        .filter(|(_, _, msg)| msg.get("action").and_then(Data::as_str) == Some("cancel_move"))
        .collect();
    assert_eq!(cancels.len(), 2);

    // A queued move offers Undo, alone or checked with others.
    workspace.send("shell", "shell", data(json!({"ops_select":"move:2"})));
    workspace.send("shell", "shell", data(json!({"ops_toggle":"move:2"})));
    let undo_tree = format!("{:?}", workspace.slot("shell").context("No shell")?.view());
    assert!(undo_tree.contains("Undo cancels it before anything reaches the server"));
    assert!(undo_tree.contains("Undo selected (1)"));
    mail.handle(data(json!({"action":"undo_move","id":2})))?;
    assert!(mail.status.contains("INBOX"), "{}", mail.status);
    let undone = mail.snapshot()?;
    assert_eq!(undone["unresolved_operations"], 2);

    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    Ok(())
}
