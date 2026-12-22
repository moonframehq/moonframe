use crate::provider::tests::*;

#[test]
fn populated_ui_actions_reader_search_draft_and_all_panes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut mail =
        Mail::new(dir.path().to_owned(), true).with_font_config(dir.path().join("ui/style.luau"));
    let mut archive = Archive::open(dir.path())?;
    moonmail_store::seed_demo(&mut archive, &FileBlobs::new(dir.path()))?;
    let mut index = crate::local::open_index(dir.path(), &archive)?;
    while crate::local::index_batch(dir.path(), &archive, &mut index)? {}
    mail.index = Some(index);
    mail.attach_test_archive(archive)?;
    mail.reader_dir = Some(tempfile::tempdir_in(dir.path())?);
    mail.refresh()?;
    let id = mail.page.rows[0].id;
    mail.select(id, true)?;
    let mut workspace = ui_workspace()?;
    workspace.set_host("mail", data(mail.snapshot()?));
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    // Exercise the Luau branch for a live hosted view as well as the browser.
    let mut native = mail.snapshot()?;
    native["preferences"]["reader_renderer"] = json!("native");
    workspace.set_host("mail", data(native));
    let shell = workspace.shell();
    let diagnostics = shell.view_diagnostics("shell");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(
        format!(
            "{:?}",
            shell.view().context("No shell view")?.snapshot().tree
        )
        .contains("mail-reader")
    );
    workspace.set_host("mail", data(mail.snapshot()?));
    mail.handle(data(json!({"action":"threaded"})))?;
    assert_eq!(mail.page.rows.len(), 24);
    let root = mail.page.rows[0].id;
    mail.handle(data(json!({"action":"expand","id":root})))?;
    assert_eq!(mail.listing()?.len(), 26);
    let child = mail.listing()?[1]["id"]
        .as_u64()
        .context("No expanded child")?;
    mail.handle(data(json!({"action":"select","id":child})))?;
    assert_eq!(
        mail.selected.as_ref().context("No selection")?.summary.id.0,
        child
    );
    assert_eq!(mail.listing()?.len(), 26);
    workspace.set_host("mail", data(mail.snapshot()?));
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    mail.handle(data(json!({"action":"expand","id":root})))?;
    assert_eq!(mail.listing()?.len(), 24);
    mail.handle(data(json!({"action":"sort","field":"sender"})))?;
    assert!(mail.query.ascending);
    mail.handle(data(json!({"action":"settings_save","interface_family":".AppleSystemUIFont","list_family":"Menlo","font_size":"14","reader_family":"Helvetica","reader_size":"15","threaded":false,"mark_read":false})))?;
    assert_eq!(
        crate::fonts::Preferences::load(dir.path())?.list_family,
        "Menlo"
    );
    // Without a saved choice the wax seal is the icon; a save may pick
    // another, a client that omits the field keeps it, and an unknown name
    // is refused without changing it.
    use crate::app_icon::AppIcon;
    assert_eq!(
        crate::fonts::Preferences::load(dir.path())?.app_icon,
        AppIcon::WaxSeal
    );
    let save = |icon: Option<&str>| {
        let mut request = json!({"action":"settings_save","interface_family":".AppleSystemUIFont","list_family":"Menlo","font_size":"14","reader_family":"Helvetica","reader_size":"15","threaded":false,"mark_read":false});
        if let Some(icon) = icon {
            request["app_icon"] = json!(icon);
        }
        data(request)
    };
    mail.handle(save(Some("orbit")))?;
    assert_eq!(
        crate::fonts::Preferences::load(dir.path())?.app_icon,
        AppIcon::Orbit
    );
    mail.handle(save(None))?;
    assert_eq!(
        crate::fonts::Preferences::load(dir.path())?.app_icon,
        AppIcon::Orbit
    );
    assert!(mail.handle(save(Some("sunset"))).is_err());
    assert_eq!(
        crate::fonts::Preferences::load(dir.path())?.app_icon,
        AppIcon::Orbit
    );
    assert_eq!(mail.page.rows.len(), 72);
    let unread = mail
        .page
        .rows
        .iter()
        .find(|row| row.unread)
        .context("No unread message")?
        .id;
    mail.select(unread, true)?;
    assert!(mail.archive()?.detail(unread)?.summary.unread);
    workspace.set_host("mail", data(mail.snapshot()?));
    mail.handle(data(json!({"action":"fonts_load"})))?;
    assert!(mail.font_families.contains(&".AppleSystemUIFont".into()));
    mail.handle(data(
        json!({"action":"font_preview","family":"Menlo","size":"14"}),
    ))?;
    if crate::reader_backend::WEB_VIEW {
        assert!(mail.font_preview_url.contains("font-"));
    } else {
        assert!(mail.font_documents.read(1, false).is_some());
    }
    // Previewing is transient and must not change saved preferences.
    assert_eq!(crate::fonts::Preferences::load(dir.path())?.reader.size, 15);
    workspace.set_host("mail", data(mail.snapshot()?));
    for page in [
        "appearance",
        "fonts",
        "reading",
        "junk",
        "sync",
        "account",
        "storage",
    ] {
        workspace.send("shell", "settings", data(json!({"page":page})));
        assert!(
            workspace.problems().is_empty(),
            "{page}: {:?}",
            workspace.problems()
        );
    }
    workspace.send("shell", "settings", data(json!({"page":"junk"})));
    workspace.take_outbox();
    workspace.send(
        "shell",
        "settings",
        data(json!({"report_picker":"you@example.com"})),
    );
    workspace.send("shell", "settings", data(json!({"report_folder":"0"})));
    workspace.send("shell", "settings", data(json!({"sieve_folder":"smart:7"})));
    let actions = workspace.take_outbox();
    assert!(
        actions
            .iter()
            .any(
                |(_, _, m)| m.get("action").and_then(Data::as_str) == Some("junk_report_folder")
                    && m.get("mailbox").and_then(Data::as_i64) == Some(0)
            )
    );
    assert!(
        actions
            .iter()
            .any(|(_, _, m)| m.get("smart_mailbox").and_then(Data::as_i64) == Some(7))
    );
    workspace.send("shell", "settings", data(json!({"page":"account"})));
    for message in [
        json!("add-account"),
        json!("provider-list"),
        json!({"provider":"google"}),
        json!({"provider":"fastmail"}),
        json!({"msg":"email","value":"synthetic@fastmail.com"}),
        json!("cancel-account"),
    ] {
        workspace.send("shell", "settings", data(message));
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
    }
    workspace.take_outbox();
    workspace.send("shell", "settings", "add-account".into());
    workspace.send("shell", "settings", data(json!({"provider":"google"})));
    workspace.send(
        "shell",
        "settings",
        data(json!({"msg":"email","value":"synthetic@gmail.com"})),
    );
    workspace.send("shell", "settings", "connect-account".into());
    let google = workspace.take_outbox();
    assert_eq!(google.len(), 1);
    assert_eq!(
        google[0].2.get("action").and_then(Data::as_str),
        Some("login")
    );
    assert_eq!(
        google[0].2.get("email").and_then(Data::as_str),
        Some("synthetic@gmail.com")
    );
    assert_eq!(
        google[0].2.get("provider").and_then(Data::as_str),
        Some("google")
    );
    assert_eq!(
        google[0]
            .2
            .get("config")
            .and_then(|config| config.get("smtp_host"))
            .and_then(Data::as_str),
        Some("smtp.gmail.com")
    );
    workspace.send("shell", "settings", "cancel-account".into());
    workspace.send("shell", "settings", "add-account".into());
    workspace.send("shell", "settings", data(json!({"provider":"fastmail"})));
    workspace.send(
        "shell",
        "settings",
        data(json!({"msg":"email","value":" synthetic@custom.test "})),
    );
    workspace.send("shell", "settings", "connect-account".into());
    let outbox = workspace.take_outbox();
    assert_eq!(
        outbox.len(),
        1,
        "manual provider choice must survive entering the email"
    );
    assert_eq!(
        outbox[0].2.get("action").and_then(Data::as_str),
        Some("login")
    );
    assert_eq!(
        outbox[0].2.get("email").and_then(Data::as_str),
        Some("synthetic@custom.test")
    );
    workspace.send("shell", "settings", "cancel-account".into());
    mail.handle(data(json!({"action":"search","value":"quieter"})))?;
    assert!(!mail.page.rows.is_empty());
    assert!(
        mail.page
            .rows
            .iter()
            .all(|row| row.subject.contains("quieter"))
    );
    // The reader never keeps a message the results do not contain.
    assert!(
        mail.selected
            .as_ref()
            .is_none_or(|detail| { mail.page.rows.iter().any(|row| row.id == detail.summary.id) })
    );
    let result = mail.page.rows[0].id;
    mail.handle(data(json!({"action":"select","id":result.0})))?;
    mail.handle(data(json!({"action":"reply"})))?;
    let draft = mail.draft.as_ref().context("No reply draft")?;
    assert!(draft.subject.starts_with("Re:"));
    let draft_id = draft.id.clone();
    mail.handle(data(
        json!({"action":"draft","id":draft_id,"field":"body","value":"Synthetic reply"}),
    ))?;
    assert_eq!(
        mail.archive()?
            .latest_draft()?
            .context("No saved draft")?
            .body,
        "Synthetic reply"
    );
    let attached_file = dir.path().join("synthetic.txt");
    std::fs::write(&attached_file, b"Synthetic attachment")?;
    mail.handle(data(
        json!({"action":"draft_attach","id":draft_id,"paths":[attached_file]}),
    ))?;
    let outbox_draft = Draft {
        id: "outbox-layout".into(),
        subject: "Synthetic queued message".into(),
        recipients: "peer@example.org".into(),
        ..Default::default()
    };
    let blob = FileBlobs::new(dir.path()).put(b"From: you@example.com\r\n\r\nSynthetic")?;
    mail.write_high("test_queue", move |archive| {
        archive.queue(
            &outbox_draft,
            "you@example.com",
            &blob,
            &["peer@example.org".into()],
        )
    })?;
    workspace.set_host("mail", data(mail.snapshot()?));
    for pane in [
        "compose",
        "drafts",
        "settings",
        "outbox",
        "organize",
        "operations",
        "mail",
        "rich",
        "thread",
        "links",
        "mailbox-chooser",
        "move-chooser",
        "copy-chooser",
        "folders",
        "tags",
        "rules",
        "export-selected",
        "identities",
    ] {
        workspace.send("shell", "shell", pane.into());
        assert!(
            workspace.problems().is_empty(),
            "{pane}: {:?}",
            workspace.problems()
        );
    }
    // A composer requests a separate native window. Opening it leaves the
    // mailbox view in place, and mailbox navigation cannot retarget its draft.
    workspace.send("shell", "shell", "mail".into());
    let mailbox_view = format!("{:?}", workspace.slot("shell").context("No shell")?.view());
    workspace.take_requests();
    workspace.send("provider:mail", "mail-composer", "open".into());
    assert!(
        workspace
            .take_requests()
            .iter()
            .any(|(_, request)| matches!(
                request,
                moonframe::moonframe_core::Request::Window(
                    moonframe::moonframe_core::WindowRequest::Open { name, .. }
                ) if name == "mail-composer"
            ))
    );
    assert_eq!(
        mailbox_view,
        format!("{:?}", workspace.slot("shell").context("No shell")?.view())
    );
    for toggle in ["toggle-cc", "toggle-from", "toggle-send"] {
        workspace.send("mail-composer", "mail-composer", toggle.into());
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
    }
    workspace.send("mail-composer", "mail-composer", "close-from".into());
    Account::fastmail("you@example.com")?.save(dir.path())?;
    Account::fastmail("work@example.org")?.save(dir.path())?;
    workspace.set_host("mail", data(mail.snapshot()?));
    workspace.take_outbox();
    workspace.send("mail-composer", "mail-composer", "toggle-from".into());
    workspace.send(
        "mail-composer",
        "mail-composer",
        data(json!({"from_step":1,"id":draft_id})),
    );
    workspace.send(
        "mail-composer",
        "mail-composer",
        data(json!({"from_choose":true,"id":draft_id})),
    );
    let events = workspace.take_outbox();
    let selection = events
        .iter()
        .find(|event| event.2.get("action").and_then(Data::as_str) == Some("draft_account"))
        .context("Missing From account selection")?;
    assert_eq!(
        selection.2.get("account").and_then(Data::as_str),
        Some("work@example.org")
    );
    assert_eq!(
        selection.2.get("id").and_then(Data::as_str),
        Some(draft_id.as_str())
    );
    // Escape and a changed registry both invalidate queued menu key events.
    for change_accounts in [false, true] {
        workspace.send("mail-composer", "mail-composer", "toggle-from".into());
        if change_accounts {
            Account::remove(dir.path(), "work@example.org")?;
            workspace.set_host("mail", data(mail.snapshot()?));
        } else {
            workspace.send("mail-composer", "mail-composer", "close-from".into());
        }
        workspace.send(
            "mail-composer",
            "mail-composer",
            data(json!({"from_choose":true,"id":draft_id})),
        );
        assert!(workspace.take_outbox().is_empty());
    }
    workspace.take_requests();
    workspace.send("mail-composer", "mail-composer", "toggle-from".into());
    workspace.send(
        "mail-composer",
        "mail-composer",
        data(json!({"from_step":-1,"id":draft_id})),
    );
    workspace.send(
        "mail-composer",
        "mail-composer",
        data(json!({"from_choose":true,"id":draft_id})),
    );
    assert!(workspace.take_requests().iter().any(|(_, request)| matches!(request,
        moonframe::moonframe_core::Request::Window(moonframe::moonframe_core::WindowRequest::Open { name, .. }) if name == "settings")));
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    let saved = mail.draft.clone().context("No composer draft")?;
    mail.handle(data(json!({"action":"move","value":"down"})))?;
    assert_eq!(
        mail.draft.as_ref().context("No draft after navigation")?.id,
        saved.id
    );
    mail.handle(data(json!({"action":"draft","id":saved.id,"field":"body","value":"Written while reading another message"})))?;
    mail.handle(data(json!({"action":"draft_close","id":saved.id})))?;
    assert_eq!(
        mail.archive()?
            .draft(&saved.id)?
            .context("Close lost draft")?
            .body,
        "Written while reading another message"
    );
    assert!(
        mail.handle(data(json!({"action":"draft_close","id":"stale-window"})))
            .is_err()
    );
    assert_eq!(
        mail.composer_window_event(&data(
            json!({"action":"draft_discard","id":"another-draft"})
        )),
        None
    );
    workspace.send("provider:mail", "mail-composer", "close".into());
    assert!(
        workspace
            .take_requests()
            .iter()
            .any(|(_, request)| matches!(
                request,
                moonframe::moonframe_core::Request::Window(
                    moonframe::moonframe_core::WindowRequest::Close(name)
                ) if name == "mail-composer"
            ))
    );
    workspace.send("shell", "shell", data(json!({"edit_identity":{"id":"form","account":"you@example.com","name":"You","address":"work@example.org","reply_to":"","signature":"Synthetic signature"}})));
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    mail.handle(data(json!({"action":"columns_edit","base":mail.snapshot()?["columns_key"],"operation":"toggle","field":"sender"})))?;
    mail.handle(data(json!({"action":"columns_edit","base":mail.snapshot()?["columns_key"],"operation":"toggle","field":"recipients"})))?;
    mail.handle(data(json!({"action":"columns_edit","base":mail.snapshot()?["columns_key"],"operation":"left","field":"date"})))?;
    workspace.set_host("mail", data(mail.snapshot()?));
    workspace.send("shell", "shell", "mail".into());
    workspace.send("settings", "settings", data(json!({"page":"reading"})));
    assert!(
        workspace.problems().is_empty(),
        "custom columns: {:?}",
        workspace.problems()
    );
    let inbox = mail
        .archive()?
        .role_mailbox("you@example.com", MailboxRole::Inbox)?;
    let stored = moonmail_store::StoredMime::prepare(
        &moonmail_mime::StalwartParser::default(),
        &FileBlobs::new(dir.path()),
        include_bytes!("../../moonmail-mime/tests/fixtures/attachments.eml"),
    )?;
    let fixture = mail.write_high("test_ingest_fixture", move |archive| {
        archive.ingest_stored_with_keywords(
            moonmail_store::IncomingMessage {
                account: "you@example.com",
                mailbox: inbox,
                origin: "attachment-layout",
                epoch: 0,
                uid: None,
                seen: true,
                starred: false,
                received_at: 1,
                raw: stored,
            },
            &[],
        )
    })?;
    mail.select(fixture, true)?;
    mail.handle(data(json!({"action":"attachments","message":fixture})))?;
    workspace.set_host("mail", data(mail.snapshot()?));
    workspace.send(
        "shell",
        "shell",
        data(json!({"action":"attachments","message":fixture})),
    );
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    workspace.take_outbox();
    workspace.take_requests();
    workspace.send("shell", "shell", data(json!({"attach_draft":draft_id})));
    let requests = workspace.take_requests();
    let [(_, moonframe::moonframe_core::Request::Pick(pick))] = requests.as_slice() else {
        bail!("Missing native attachment picker: {requests:?}");
    };
    assert!(pick.multiple);
    let answer = pick.answer(Some(vec![dir.path().join("synthetic.txt")]));
    workspace.send("shell", "shell", answer);
    let outgoing = workspace.take_outbox();
    assert_eq!(outgoing.len(), 1);
    assert_eq!(
        outgoing[0].2.get("action").and_then(Data::as_str),
        Some("draft_attach")
    );
    assert_eq!(
        outgoing[0].2.get("id").and_then(Data::as_str),
        Some(draft_id.as_str())
    );
    workspace.send(
        "shell",
        "shell",
        data(json!({"save_attachment":"0.1","message":fixture,"name":"sample.bin"})),
    );
    let requests = workspace.take_requests();
    let [(_, moonframe::moonframe_core::Request::Pick(pick))] = requests.as_slice() else {
        bail!("Missing native export picker: {requests:?}");
    };
    assert_eq!(pick.name.as_deref(), Some("sample.bin"));
    workspace.send(
        "shell",
        "shell",
        pick.answer(Some(vec![dir.path().join("export.bin")])),
    );
    let outgoing = workspace.take_outbox();
    assert_eq!(outgoing.len(), 1);
    assert_eq!(
        outgoing[0].2.get("action").and_then(Data::as_str),
        Some("attachment_save")
    );
    assert_eq!(
        outgoing[0].2.get("message").and_then(Data::as_i64),
        Some(fixture.0 as i64)
    );
    workspace.send(
        "shell",
        "shell",
        data(json!({"action":"draft_attach","id":draft_id,"cancelled":true})),
    );
    assert!(
        workspace.take_outbox().is_empty(),
        "cancelled native pickers must not edit a draft"
    );
    assert!(
        mail.handle(data(json!({"action":"queue"}))).is_err(),
        "demo cannot send"
    );
    assert!(
        mail.handle(data(json!({"action":"sync"}))).is_err(),
        "demo cannot connect"
    );
    Ok(())
}
