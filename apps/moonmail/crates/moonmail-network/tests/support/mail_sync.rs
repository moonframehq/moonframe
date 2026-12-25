use crate::*;

#[test]
fn disabled_folder_is_listed_without_selecting_it() -> Result {
    let fixture = Fixture::new(false, false)?;
    let peer = fixture.peer(0, TlsMode::Implicit)?;
    let archive = Archive::open(peer.root.path())?;
    let inbox = archive.mailbox(&peer.account.email, "INBOX")?;
    archive.set_sync_enabled(inbox, false)?;
    fixture.sync(&peer)?;
    let folders = archive.mailboxes()?;
    assert!(
        folders
            .iter()
            .any(|f| f.id == inbox && f.epoch == 0 && !f.sync_enabled)
    );
    assert!(folders.iter().any(|f| f.id != inbox && f.epoch != 0));
    archive.set_sync_enabled(inbox, true)?;
    fixture.sync(&peer)?;
    assert!(
        archive
            .mailboxes()?
            .iter()
            .any(|f| f.id == inbox && f.epoch != 0)
    );
    Ok(())
}

#[test]
fn remote_draft_round_trip_replace_pull_send_and_discard() -> Result {
    let fixture = Fixture::new(false, false)?;
    let a = fixture.peer(0, TlsMode::Implicit)?;
    let b = fixture.peer(0, TlsMode::Implicit)?;
    let mut draft = Draft {
        id: "editable".into(),
        account: a.account.email.clone(),
        body: "unfinished".into(),
        ..Default::default()
    };
    let store = Archive::open(a.root.path())?;
    store.save_draft(&draft)?;
    fixture.sync(&a)?;
    let mut imap = fixture.incoming(&a)?;
    let first = imap.snapshot("Drafts")?;
    assert_eq!(first.messages.len(), 1);
    assert!(first.messages[0].seen);
    let old = first.messages[0].uid;
    let mut observer = fixture.session(&a)?;
    observer.examine("Drafts")?;
    let flags = observer.uid_fetch(old.to_string(), "(UID FLAGS)")?;
    let flags = flags.iter().next().ok_or("missing remote draft")?.flags();
    assert!(flags.contains(&imap::types::Flag::Draft) && flags.contains(&imap::types::Flag::Seen));
    draft.subject = "revised".into();
    draft.bcc = ACCOUNTS[1].into();
    draft.attachments.push(DraftAttachment {
        calendar_reply: false,
        id: "slot".into(),
        name: "sample.bin".into(),
        blob: FileBlobs::attachments(a.root.path()).put(b"test")?,
        bytes: 4,
    });
    store.save_draft(&draft)?;
    fixture.sync(&a)?;
    let next = imap.snapshot("Drafts")?;
    assert_eq!(next.messages.len(), 1);
    assert!(old < next.messages[0].uid);
    fixture.sync(&b)?;
    let other = Archive::open(b.root.path())?;
    let pulled = other.latest_draft()?.ok_or("expected remote draft")?;
    assert_eq!(pulled.subject, "revised");
    assert_eq!(pulled.body.trim(), "unfinished");
    assert_eq!(pulled.bcc, ACCOUNTS[1]);
    assert_eq!(
        FileBlobs::attachments(b.root.path()).get(&pulled.attachments[0].blob)?,
        b"test"
    );
    b.send(&fixture, &pulled, false)?;
    fixture.sync(&b)?;
    assert!(imap.snapshot("Drafts")?.messages.is_empty());
    fixture.sync(&a)?;
    assert_eq!(store.draft_count()?, 0);

    imap.append_draft(
        &write()?,
        "Drafts",
        b"From: sender@example.org\r\nSubject: foreign\r\n\r\nexternal",
    )?;
    fixture.sync(&a)?;
    let foreign = store.latest_draft()?.ok_or("missing external draft")?;
    assert_eq!(foreign.subject, "foreign");
    store.discard_draft(&foreign.id)?;
    fixture.sync(&a)?;
    assert!(imap.snapshot("Drafts")?.messages.is_empty());
    assert_eq!(store.draft_count()?, 0);
    Ok(())
}

#[test]
fn incremental_drafts_keep_untouched_messages() -> Result {
    let fixture = Fixture::new(false, false)?;
    let peer = fixture.peer(0, TlsMode::Implicit)?;
    let mut session = fixture.incoming(&peer)?;
    session.append_draft(&write()?, "Drafts", b"Subject: earlier\r\n\r\none")?;
    fixture.sync(&peer)?;
    let archive = Archive::open(peer.root.path())?;
    let first = archive.latest_draft()?.ok_or("missing original draft")?;
    session.append_draft(&write()?, "Drafts", b"Subject: later\r\n\r\ntwo")?;
    fixture.sync(&peer)?;
    assert_eq!(archive.draft_count()?, 2);
    assert_eq!(
        archive
            .draft(&first.id)?
            .ok_or("original draft retired")?
            .subject,
        "earlier"
    );
    Ok(())
}

#[test]
fn permanent_delete_is_bound_to_folder_epoch_and_confirmed_uids() -> Result {
    use moonmail_store::DeletionTarget;
    let fixture = Fixture::new(false, false)?;
    let a = fixture.peer(0, TlsMode::Implicit)?;
    let mut imap = fixture.incoming(&a)?;
    for role in [MailboxRole::Trash, MailboxRole::Junk] {
        let folder = if role == MailboxRole::Trash {
            "Trash"
        } else {
            "Junk"
        };
        imap.append_sent(&write()?, folder, b"Subject: first\r\n\r\nfirst")?;
        imap.append_sent(&write()?, folder, b"Subject: second\r\n\r\nsecond")?;
        fixture.sync(&a)?;
        let mut store = Archive::open(a.root.path())?;
        let mailbox = store.role_mailbox(&a.account.email, role)?;
        let snapshot = imap.snapshot(folder)?;
        let first = snapshot.messages[0].uid;
        let upper = snapshot.messages[1].uid;
        let mut observer = fixture.session(&a)?;
        observer.select(folder)?;
        observer.uid_store(upper.to_string(), "+FLAGS.SILENT (\\Deleted)")?;
        assert_eq!(
            imap.expunge_uid(&write()?, folder, snapshot.epoch.wrapping_add(1), first)?,
            moonmail_network::ExpungeOutcome::Stale
        );
        assert_eq!(imap.snapshot(folder)?.messages.len(), 2);
        let flags = observer.uid_fetch(first.to_string(), "(UID FLAGS)")?;
        assert!(
            !flags
                .iter()
                .next()
                .ok_or("stale preflight removed UID")?
                .flags()
                .contains(&imap::types::Flag::Deleted)
        );
        let page = store.page(
            &moonmail_core::MailQuery {
                mailbox: Some(mailbox),
                ..Default::default()
            },
            10,
        )?;
        let first_id = page
            .rows
            .iter()
            .find(|row| row.subject == "first")
            .ok_or("first occurrence")?
            .id;
        store.queue_expunge(
            &a.account.email,
            mailbox,
            folder,
            snapshot.epoch,
            role,
            DeletionTarget::Message(first_id, first),
        )?;
        fixture.sync(&a)?;
        assert_eq!(imap.snapshot(folder)?.messages.len(), 1);
        store.queue_expunge(
            &a.account.email,
            mailbox,
            folder,
            snapshot.epoch,
            role,
            DeletionTarget::Through(upper),
        )?;
        imap.append_sent(&write()?, folder, b"Subject: later\r\n\r\nkeep")?;
        fixture.sync(&a)?;
        let remaining = imap.snapshot(folder)?;
        assert_eq!(remaining.messages.len(), 1);
        assert!(remaining.messages[0].uid > upper);
    }
    Ok(())
}

#[test]
fn scan_recovers_append_without_acknowledgement_by_message_id() -> Result {
    let fixture = Fixture::new(false, false)?;
    let peer = fixture.peer(0, TlsMode::Implicit)?;
    let mut archive = Archive::open(peer.root.path())?;
    let draft = Draft {
        id: "interrupted".into(),
        subject: "unfinished".into(),
        account: peer.account.email.clone(),
        ..Default::default()
    };
    archive.save_draft(&draft)?;
    let (_, revision) = archive
        .dirty_draft(&draft.account, 0)?
        .ok_or("missing revision")?;
    let message_id = "synthetic-attempt@moonmail.local";
    assert!(archive.claim_draft_upload(&draft, revision, "Drafts", message_id)?);
    let mut incoming = fixture.incoming(&peer)?;
    incoming.append_draft(
        &write()?,
        "Drafts",
        format!("Message-ID: <{message_id}>\r\nSubject: unfinished\r\n\r\n").as_bytes(),
    )?;
    // The socket worker stopped before writing the APPEND receipt.
    drop(archive);
    fixture.sync(&peer)?;
    let mut archive = Archive::open(peer.root.path())?;
    assert_eq!(archive.unresolved_remote_count()?, 0);
    assert_eq!(archive.draft_count()?, 1);
    assert!(archive.dirty_draft(&draft.account, 0)?.is_none());
    assert_eq!(incoming.snapshot("Drafts")?.messages.len(), 1);
    archive.discard_draft(&draft.id)?;
    fixture.sync(&peer)?;
    assert!(incoming.snapshot("Drafts")?.messages.is_empty());
    Ok(())
}

#[test]
fn condstore_delta_recovers_after_cancellation_and_reconciles_expunge() -> Result {
    let fixture = Fixture::new(false, false)?;
    let peer = fixture.peer(0, TlsMode::Implicit)?;
    let mut remote = fixture.incoming(&peer)?;
    for uid in 1..=3 {
        remote.append_sent(
            &write()?,
            "INBOX",
            format!("Subject: {uid}\r\n\r\nFixture").as_bytes(),
        )?;
    }
    let mut archive = Archive::open(peer.root.path())?;
    let mailbox = archive.mailbox(&peer.account.email, "INBOX")?;
    let stop = std::cell::Cell::new(false);
    let result = synchronize_cancellable(
        &mut remote,
        &peer.account,
        &mut archive,
        &FileBlobs::new(peer.root.path()),
        |s| {
            if s.starts_with("Downloaded") {
                stop.set(true)
            }
        },
        || stop.get(),
    );
    assert!(matches!(
        result,
        Err(moonmail_network::SyncError::Cancelled)
    ));
    assert_eq!(archive.total()?, 1);
    assert_eq!(archive.sync_checkpoint(mailbox)?, None);
    fixture.sync(&peer)?;
    let before = archive
        .sync_checkpoint(mailbox)?
        .ok_or("no initial checkpoint")?;
    fixture.sync(&peer)?;
    assert_eq!(archive.sync_checkpoint(mailbox)?, Some(before));
    remote.select_uid("INBOX", 2)?;
    remote.flag(&write()?, 2, "flagged", true)?;
    remote.remove_copied_source(&write()?, 1)?;
    remote.append_sent(&write()?, "INBOX", b"Subject: 4\r\n\r\nFixture")?;
    fixture.sync(&peer)?;
    let after = archive
        .sync_checkpoint(mailbox)?
        .ok_or("no delta checkpoint")?;
    assert_eq!(after.upper, 4);
    assert!(after.highest_modseq > before.highest_modseq);
    let rows = archive.page(&Default::default(), 10)?.rows;
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().any(|r| r.subject == "2" && r.starred));
    assert!(rows.iter().any(|r| r.subject == "4"));
    assert!(rows.iter().all(|r| r.subject != "1"));
    assert_eq!(archive.total()?, 4);
    Ok(())
}

#[test]
fn live_workers_push_flush_and_pause_independently() -> Result {
    use {
        moonmail_network::{LiveAccount, LiveStatus},
        std::{
            sync::atomic::{AtomicUsize, Ordering},
            time::{Duration, Instant},
        },
    };

    #[track_caller]
    fn until(mut observed: impl FnMut() -> bool) -> Result {
        let caller = std::panic::Location::caller();
        let end = Instant::now() + Duration::from_secs(20);
        while !observed() {
            if Instant::now() >= end {
                return Err(format!("live worker missed fixture deadline at {caller}").into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    let fixture = Fixture::new(false, false)?;
    let server = fixture._server.as_ref().ok_or("expected native fixture")?;
    let healthy = fixture.peer(0, TlsMode::Implicit)?;
    let failing = fixture.peer(1, TlsMode::Implicit)?;
    let root = healthy.root.path();
    let mut archive = Archive::open(root)?;
    let tls = fixture.imap.clone();
    let (release_login, gate) = std::sync::mpsc::channel();
    let bad = LiveAccount::start_with(root.into(), failing.account, 15, move |a| {
        gate.recv_timeout(Duration::from_secs(30))
            .map_err(|_| moonmail_network::Error::Invalid("Fixture login gate expired"))?;
        let mut credentials = secret();
        credentials.value = "wrong synthetic password".into();
        RustImap::connect_with_tls(a, &credentials, &tls)
    })?;
    let tls = fixture.imap.clone();
    let connections = Arc::new(AtomicUsize::new(0));
    let count = connections.clone();
    let live = LiveAccount::start_with(root.into(), healthy.account.clone(), 15, move |a| {
        count.fetch_add(1, Ordering::Relaxed);
        RustImap::connect_with_tls(a, &secret(), &tls)
    })?;
    // The healthy account reaches IDLE while its peer is still connecting.
    until(|| {
        for event in live.events() {
            if let LiveStatus::Error { error, .. } = event {
                panic!("healthy fixture worker failed before IDLE: {error}");
            }
        }
        server.idle_counts() == (1, 0)
    })?;
    release_login.send(())?;
    until(|| {
        bad.events()
            .any(|event| matches!(event, LiveStatus::Error { retry: None, .. }))
    })?;
    let raw = b"Subject: push\r\nMessage-ID: <push@moonmail.test>\r\nFrom: sender@moonmail.test\r\nTo: bob@moonmail.test\r\n\r\nfixture body\r\n";
    let mut probe = fixture.incoming(&healthy)?;
    probe.append_sent(&write()?, "INBOX", raw)?;
    until(|| server.idle_counts() == (2, 1))?;
    let id = healthy.observe(raw, MailboxRole::Inbox)?;
    archive.set_flag(id, "flagged", true)?;
    live.flush();
    until(|| server.idle_counts() == (3, 2))?;
    assert!(probe.snapshot("INBOX")?.messages.iter().any(|m| m.starred));
    let uid = probe
        .snapshot("INBOX")?
        .messages
        .first()
        .ok_or("missing remote message")?
        .uid;
    probe.flag(&write()?, uid, "flagged", false)?;
    until(|| server.idle_counts() == (4, 3))?;
    assert!(!archive.detail(id)?.summary.starred);
    archive.queue_moves(
        &[id],
        None,
        moonmail_store::MoveTarget::Role(MailboxRole::Archive),
    )?;
    live.flush();
    until(|| server.idle_counts() == (5, 4))?;
    assert!(probe.snapshot("INBOX")?.messages.is_empty());
    healthy.observe(raw, MailboxRole::Archive)?;
    assert_eq!(connections.load(Ordering::Relaxed), 1);
    live.pause();
    until(|| server.idle_counts() == (5, 5))?;
    until(|| live.events().any(|s| matches!(s, LiveStatus::Paused)))?;
    live.flush();
    std::thread::sleep(Duration::from_millis(350));
    assert_eq!(server.idle_counts(), (5, 5));
    live.sync();
    until(|| server.idle_counts() == (6, 5))?;
    drop(live);
    until(|| server.idle_counts() == (6, 6))?;
    Ok(())
}

#[test]
fn focusing_a_folder_syncs_it_in_manual_mode_without_syncing_other_folders() -> Result {
    use {
        moonmail_core::MailQuery,
        moonmail_network::{LiveAccount, LiveStatus},
        std::time::{Duration, Instant},
    };
    let fixture = Fixture::new(false, true)?;
    let peer = fixture.peer(0, TlsMode::Implicit)?;
    let mut probe = fixture.incoming(&peer)?;
    let archive_raw = b"Subject: Archived folder item\r\nMessage-ID: <cm@moonmail.test>\r\nFrom: sender@moonmail.test\r\nTo: alice@moonmail.test\r\n\r\nFolder body\r\n";
    let inbox_raw = b"Subject: Unsynced inbox\r\nMessage-ID: <in@moonmail.test>\r\nFrom: sender@moonmail.test\r\nTo: alice@moonmail.test\r\n\r\nInbox body\r\n";
    probe.append_sent(&write()?, "Archive", archive_raw)?;
    probe.append_sent(&write()?, "INBOX", inbox_raw)?;

    let archive = Archive::open(peer.root.path())?;
    let inbox_id = archive.mailbox(&peer.account.email, "INBOX")?;
    let archive_id = archive.mailbox(&peer.account.email, "Archive")?;

    let imap = fixture.imap.clone();
    let secret = peer.secret.clone();
    let live = LiveAccount::start_with(
        peer.root.path().to_owned(),
        peer.account.clone(),
        0,
        move |a| RustImap::connect_with_tls(a, &secret, &imap),
    )?;
    fn until(mut ready: impl FnMut() -> Result<bool>) -> Result {
        let end = Instant::now() + Duration::from_secs(10);
        while !ready()? {
            assert!(Instant::now() < end, "timed out waiting for focused sync");
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(())
    }
    until(|| Ok(live.events().any(|s| matches!(s, LiveStatus::Manual))))?;
    live.focus("Archive");
    until(|| {
        let rows = archive
            .page(
                &MailQuery {
                    mailbox: Some(archive_id),
                    ..Default::default()
                },
                10,
            )?
            .rows;
        Ok(rows.len() == 1)
    })?;
    // Manual-mode folder focus syncs only the selected folder, not the whole account.
    assert!(
        archive
            .page(
                &MailQuery {
                    mailbox: Some(inbox_id),
                    ..Default::default()
                },
                10,
            )?
            .rows
            .is_empty()
    );
    Ok(())
}

#[test]
fn focusing_drafts_in_manual_mode_imports_remote_drafts_for_editing() -> Result {
    use {
        moonmail_network::{LiveAccount, LiveStatus},
        std::time::{Duration, Instant},
    };
    let fixture = Fixture::new(false, true)?;
    let peer = fixture.peer(0, TlsMode::Implicit)?;
    let mut probe = fixture.incoming(&peer)?;
    let draft_raw = b"From: alice@moonmail.test\r\nTo: bob@moonmail.test\r\nSubject: Focused draft\r\nMessage-ID: <focused-draft@moonmail.test>\r\n\r\nDraft body from server\r\n";
    probe.append_draft(&write()?, "Drafts", draft_raw)?;

    let archive = Archive::open(peer.root.path())?;
    let drafts_id = archive.mailbox(&peer.account.email, "Drafts")?;
    archive.mailbox_server_role(drafts_id, Some(MailboxRole::Drafts))?;

    let imap = fixture.imap.clone();
    let secret = peer.secret.clone();
    let live = LiveAccount::start_with(
        peer.root.path().to_owned(),
        peer.account.clone(),
        0,
        move |a| RustImap::connect_with_tls(a, &secret, &imap),
    )?;
    fn until(mut ready: impl FnMut() -> Result<bool>) -> Result {
        let end = Instant::now() + Duration::from_secs(10);
        while !ready()? {
            assert!(Instant::now() < end, "timed out waiting for focused drafts");
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(())
    }
    until(|| Ok(live.events().any(|s| matches!(s, LiveStatus::Manual))))?;
    live.focus("Drafts");
    until(|| {
        Ok(archive
            .drafts(None, 10)?
            .rows
            .iter()
            .any(|draft| draft.subject == "Focused draft"))
    })?;
    Ok(())
}

/// Another client files or deletes a message after Moonmail queued its own
/// move. Moonmail sends nothing, checks the destination by Message-ID, and
/// records done (already there) or failed (gone), never "remains in INBOX".
#[test]
fn a_move_another_client_made_first_is_recorded_without_sending() -> Result {
    use {moonmail_core::MailQuery, moonmail_network::Presence, moonmail_store::MoveTarget};
    let fixture = Fixture::new(false, false)?;
    let a = fixture.peer(0, TlsMode::Implicit)?;
    let mut setup = fixture.incoming(&a)?;
    for n in 1..=2 {
        let raw = format!(
            "From: peer@example.org\r\nTo: {}\r\nSubject: Other client {n}\r\nMessage-ID: <other-{n}@example.org>\r\n\r\nSynthetic body {n}",
            ACCOUNTS[0]
        );
        assert!(setup.append_sent(&write()?, "INBOX", raw.as_bytes())?);
    }
    assert_eq!(
        setup.find_message_id("INBOX", "other-1@example.org")?,
        Presence::Found
    );
    assert_eq!(
        setup.find_message_id("Archive", "other-1@example.org")?,
        Presence::Missing
    );
    drop(setup);
    fixture.sync(&a)?;

    let mut archive = Archive::open(a.root.path())?;
    let inbox = archive.role_mailbox(ACCOUNTS[0], MailboxRole::Inbox)?;
    let filed = archive.role_mailbox(ACCOUNTS[0], MailboxRole::Archive)?;
    let folder = |mailbox| MailQuery {
        mailbox: Some(mailbox),
        ..Default::default()
    };
    let mut rows = archive.page(&folder(inbox), 10)?.rows;
    rows.sort_by_key(|row| row.subject.clone());
    let ids: Vec<_> = rows.iter().map(|row| row.id).collect();
    assert_eq!(ids.len(), 2);
    archive.queue_moves(&ids, Some(inbox), MoveTarget::Role(MailboxRole::Archive))?;
    drop(archive);

    // The other client: files the first in Archive, deletes the second.
    let mut other = fixture.incoming(&a)?;
    let uids: Vec<_> = other
        .snapshot("INBOX")?
        .messages
        .iter()
        .map(|m| m.uid)
        .collect();
    other.move_message(&write()?, uids[0], "Archive")?;
    other.move_message(&write()?, uids[1], "Trash")?;
    drop(other);
    fixture.sync(&a)?;

    let archive = Archive::open(a.root.path())?;
    let mut operations = archive.move_operations()?;
    operations.sort_by_key(|operation| operation.subject.clone());
    let outcome: Vec<_> = operations
        .iter()
        .map(|operation| {
            (
                operation.state.as_str(),
                operation.detail.split(" (").next().unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        outcome,
        [
            ("done", "Already in Archive on the server"),
            ("failed", "No longer in INBOX on the server")
        ]
    );
    assert!(archive.page(&folder(inbox), 10)?.rows.is_empty());
    assert_eq!(archive.page(&folder(filed), 10)?.rows.len(), 1);
    // Exactly the other client's two messages exist on the server: nothing was moved twice.
    let mut check = fixture.incoming(&a)?;
    assert!(check.snapshot("INBOX")?.messages.is_empty());
    assert_eq!(check.snapshot("Archive")?.messages.len(), 1);
    assert_eq!(check.snapshot("Trash")?.messages.len(), 1);
    Ok(())
}

/// A read-only account downloads new mail but sends nothing and changes
/// nothing on the server. Its own changes stay queued and go out once the
/// account is writable again.
#[test]
fn read_only_account_syncs_but_never_changes_the_server() -> Result {
    use {
        moonmail_core::{FolderChange, MailQuery},
        moonmail_network::Error,
        moonmail_store::MoveTarget,
    };
    let fixture = Fixture::new(false, false)?;
    let mut a = fixture.peer(0, TlsMode::Implicit)?;
    let raw = format!(
        "From: peer@example.org\r\nTo: {}\r\nSubject: Read-only\r\nMessage-ID: <read-only@example.org>\r\n\r\nSynthetic body",
        ACCOUNTS[0]
    );
    assert!(
        fixture
            .incoming(&a)?
            .append_sent(&write()?, "INBOX", raw.as_bytes())?
    );
    a.account.read_only = true;
    let server = fixture._server.as_ref().ok_or("expected native fixture")?;
    let setup = server.changes().len();
    let read_only = |result: moonmail_network::Result<_>| matches!(result, Err(Error::ReadOnly));
    // No write permission exists for the account, so no write can be called
    // on its behalf.
    assert!(read_only(a.account.write_access().map(drop)));

    // Even handed another account's permission, the read-only connection
    // refuses every mutation before sending a command.
    let mut incoming = fixture.incoming(&a)?;
    let uid = incoming.snapshot("INBOX")?.messages[0].uid;
    assert!(read_only(
        incoming
            .append_sent(&write()?, "INBOX", b"Subject: x\r\n\r\nx")
            .map(drop)
    ));
    assert!(read_only(incoming.flag(&write()?, uid, "seen", true)));
    assert!(read_only(
        incoming.move_message(&write()?, uid, "Archive").map(drop)
    ));
    assert!(read_only(
        incoming.copy_message(&write()?, uid, "Archive").map(drop)
    ));
    assert!(read_only(
        incoming.remove_copied_source(&write()?, uid).map(drop)
    ));
    assert!(read_only(
        incoming
            .edit_folder(
                &write()?,
                &FolderChange::Create {
                    name: "Made read-only".into()
                }
            )
            .map(drop)
    ));
    drop(incoming);

    // Sync still downloads; queued edits stay local and queued.
    fixture.sync(&a)?;
    let mut archive = Archive::open(a.root.path())?;
    let inbox = archive.role_mailbox(ACCOUNTS[0], MailboxRole::Inbox)?;
    let rows = archive
        .page(
            &MailQuery {
                mailbox: Some(inbox),
                ..Default::default()
            },
            10,
        )?
        .rows;
    assert_eq!(rows.len(), 1);
    archive.set_flag(rows[0].id, "flagged", true)?;
    archive.queue_moves(
        &[rows[0].id],
        Some(inbox),
        MoveTarget::Role(MailboxRole::Archive),
    )?;
    drop(archive);
    fixture.sync(&a)?;
    let archive = Archive::open(a.root.path())?;
    assert_eq!(archive.move_operations()?[0].state.as_str(), "queued");
    assert_eq!(archive.pending_flags(ACCOUNTS[0])?.len(), 1);
    // The dry-run log says what would have gone to the server.
    let logged = archive.dry_runs(10)?;
    let commands: Vec<_> = logged
        .iter()
        .map(|entry| (entry.kind.as_str(), entry.command.as_str()))
        .collect();
    assert!(commands.contains(&(
        "move",
        format!("UID MOVE {uid} \"Archive\" from INBOX").as_str()
    )));
    assert!(commands.contains(&(
        "flag",
        format!("UID STORE {uid} +FLAGS.SILENT (\\Flagged) in INBOX").as_str()
    )));
    assert!(logged.iter().all(|entry| entry.target == "Read-only"));
    drop(archive);
    let mut session = fixture.session(&a)?;
    session.examine("INBOX")?;
    let fetched = session.uid_fetch(uid.to_string(), "(UID FLAGS)")?;
    let message = fetched.iter().next().ok_or("message left INBOX")?;
    assert!(!message.flags().contains(&imap::types::Flag::Flagged));
    assert_eq!(session.examine("Archive")?.exists, 0);
    session.logout()?;

    // Sending refuses before any connection and leaves the message queued.
    let draft = Draft {
        id: "read-only".into(),
        account: a.account.email.clone(),
        recipients: ACCOUNTS[1].into(),
        subject: "Never sent".into(),
        body: "Synthetic".into(),
        ..Default::default()
    };
    let error = a
        .send(&fixture, &draft, false)
        .err()
        .ok_or("read-only sent")?;
    assert!(matches!(
        error.downcast_ref::<Error>(),
        Some(Error::ReadOnly)
    ));
    let archive = Archive::open(a.root.path())?;
    assert!(
        archive
            .outbox()?
            .iter()
            .all(|item| item.state.as_str() == "queued")
    );
    assert!(
        archive
            .dry_runs(10)?
            .iter()
            .any(|entry| entry.kind == "send"
                && entry.target == "Never sent"
                && entry.action == format!("Send to {}", ACCOUNTS[1]))
    );
    drop(archive);

    // Nothing that could change mail reached the server while read-only.
    assert_eq!(server.changes()[setup..], [] as [String; 0]);

    // Writable again: the queued flag and move go out.
    a.account.read_only = false;
    fixture.sync(&a)?;
    let archive = Archive::open(a.root.path())?;
    assert_eq!(archive.move_operations()?[0].state.as_str(), "done");
    assert!(archive.pending_flags(ACCOUNTS[0])?.is_empty());
    let mut session = fixture.session(&a)?;
    assert_eq!(session.examine("Archive")?.exists, 1);
    let fetched = session.fetch("1", "(FLAGS)")?;
    let message = fetched
        .iter()
        .next()
        .ok_or("message missing from Archive")?;
    assert!(message.flags().contains(&imap::types::Flag::Flagged));
    session.logout()?;
    // The tripwire also sees a body FETCH without PEEK, which marks mail read.
    let mut session = fixture.session(&a)?;
    session.examine("INBOX")?;
    session.fetch("1", "BODY[]")?;
    session.logout()?;
    assert!(
        server
            .changes()
            .last()
            .is_some_and(|change| change.ends_with("FETCH (marks read)"))
    );
    Ok(())
}

/// The background worker the app runs, for a read-only account: it syncs and
/// idles, but the server's tripwire records no command that changes mail,
/// even after local edits and an explicit flush.
#[test]
fn read_only_worker_never_sends_a_change_command() -> Result {
    use {
        moonmail_core::MailQuery,
        moonmail_network::LiveAccount,
        moonmail_store::MoveTarget,
        std::time::{Duration, Instant},
    };
    fn until(mut observed: impl FnMut() -> Result<bool>) -> Result {
        let end = Instant::now() + Duration::from_secs(10);
        while !observed()? {
            if Instant::now() >= end {
                return Err("read-only worker missed fixture deadline".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
    let fixture = Fixture::new(false, false)?;
    let server = fixture._server.as_ref().ok_or("expected native fixture")?;
    let mut a = fixture.peer(0, TlsMode::Implicit)?;
    let raw = format!(
        "From: peer@example.org\r\nTo: {}\r\nSubject: Tripwire\r\nMessage-ID: <tripwire@example.org>\r\n\r\nSynthetic body",
        ACCOUNTS[0]
    );
    assert!(
        fixture
            .incoming(&a)?
            .append_sent(&write()?, "INBOX", raw.as_bytes())?
    );
    // The tripwire sees the setup's own APPEND, so silence below means something.
    let setup = server.changes().len();
    assert_eq!(server.changes(), [format!("{} APPEND", ACCOUNTS[0])]);
    a.account.read_only = true;

    let tls = fixture.imap.clone();
    let live = LiveAccount::start_with(
        a.root.path().into(),
        a.account.clone(),
        15,
        move |account| RustImap::connect_with_tls(account, &secret(), &tls),
    )?;
    until(|| Ok(server.idle_counts().0 >= 1))?;
    let mut archive = Archive::open(a.root.path())?;
    let inbox = archive.role_mailbox(ACCOUNTS[0], MailboxRole::Inbox)?;
    let id = archive
        .page(
            &MailQuery {
                mailbox: Some(inbox),
                ..Default::default()
            },
            10,
        )?
        .rows
        .first()
        .ok_or("worker did not sync INBOX")?
        .id;
    archive.set_flag(id, "flagged", true)?;
    archive.set_keywords(&[id], "Prototype", true)?;
    archive.queue_moves(&[id], Some(inbox), MoveTarget::Role(MailboxRole::Archive))?;
    let idles = server.idle_counts().0;
    live.flush();
    // The flushed pass ends in IDLE again instead of spinning on the queue.
    until(|| Ok(server.idle_counts().0 > idles))?;
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        server.idle_counts().0 <= idles + 2,
        "queued changes kept a read-only worker busy"
    );
    let kinds: Vec<_> = archive
        .dry_runs(10)?
        .into_iter()
        .map(|entry| entry.kind)
        .collect();
    for kind in ["flag", "keyword", "move"] {
        assert!(
            kinds.iter().any(|k| k == kind),
            "{kind} not logged: {kinds:?}"
        );
    }
    drop(live);
    assert_eq!(server.changes()[setup..], [] as [String; 0]);
    Ok(())
}
