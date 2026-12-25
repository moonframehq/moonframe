use {
    super::{
        ACCOUNT, TestResult,
        fake_server::{FakeFolder, FakeGraphServer, FakeMessage},
        sample_mime, writable_access,
    },
    moonmail_core::{BlobStore, MailQuery, MailRepository, MailboxRole},
    moonmail_network::{
        Account, Auth, CredentialStore, ExposeSecret, Provider, SecretString, Service, Submission,
        SubmissionFailure, Transport, calendar_key, graph::Client,
        prepare_message_with_attachments, prepare_redirect,
    },
    moonmail_store::{
        Archive, DeletionTarget, Draft, DraftAttachment, FileBlobs, FolderEdit, RedirectSource,
    },
    std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    },
};

#[derive(Clone, Default)]
struct MemoryCreds(Arc<Mutex<HashMap<String, String>>>);

impl CredentialStore for MemoryCreds {
    type Error = std::io::Error;
    type Guard = ();

    fn lock(&self, _account: &str) -> Result<Self::Guard, Self::Error> {
        Ok(())
    }

    fn load(&self, account: &str) -> Result<Option<SecretString>, Self::Error> {
        let map = self
            .0
            .lock()
            .map_err(|_| std::io::Error::other("poisoned"))?;
        Ok(map.get(account).cloned().map(SecretString::from))
    }

    fn save(&self, account: &str, secret: &SecretString) -> Result<(), Self::Error> {
        let mut map = self
            .0
            .lock()
            .map_err(|_| std::io::Error::other("poisoned"))?;
        map.insert(account.to_owned(), secret.expose_secret().to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), Self::Error> {
        let mut map = self
            .0
            .lock()
            .map_err(|_| std::io::Error::other("poisoned"))?;
        map.remove(account);
        Ok(())
    }
}

#[cfg(not(feature = "read-only"))]
#[test]
fn graph_submit_delivers_bcc_recipients_and_rejects_redirects() -> TestResult {
    let server = FakeGraphServer::start("tok-bcc")?;
    let dir = tempfile::tempdir()?;
    let blobs = FileBlobs::new(dir.path());
    let account = Account::microsoft_graph(ACCOUNT)?;
    let access = writable_access()?;
    let mut client =
        Client::with_base_url(server.base_url(), "tok-bcc".into())?.with_write_access(access);
    let access = writable_access()?;

    // 1. Standard message with To + Cc + Bcc: stored MIME omits Bcc, wire MIME carries Bcc.
    let draft = Draft {
        id: "d-bcc".into(),
        account: ACCOUNT.into(),
        recipients: "alice@example.test".into(),
        cc: "carol@example.test".into(),
        bcc: "blind@example.test, shadow@example.test".into(),
        subject: "With Bcc".into(),
        body: "Secret copy".into(),
        ..Draft::default()
    };
    let (raw, recipients) = prepare_message_with_attachments(&account, &draft, &blobs)?;
    let raw_str = String::from_utf8_lossy(&raw);
    assert!(!raw_str.contains("blind@example.test"));
    assert!(!raw_str.contains("shadow@example.test"));

    client.submit(&access, ACCOUNT, &recipients, &raw)?;
    let sent = server.sent_mimes();
    assert_eq!(sent.len(), 1);
    let wire_str = String::from_utf8_lossy(&sent[0]);
    assert!(wire_str.contains("Bcc:"));
    assert!(wire_str.contains("blind@example.test"));
    assert!(wire_str.contains("shadow@example.test"));
    assert!(wire_str.contains("alice@example.test"));

    // 2. Bcc-only message (no To/Cc headers).
    let bcc_only = Draft {
        id: "d-bcc-only".into(),
        account: ACCOUNT.into(),
        bcc: "only-blind@example.test".into(),
        subject: "Bcc Only".into(),
        body: "Body".into(),
        ..Draft::default()
    };
    let (raw_only, recipients_only) =
        prepare_message_with_attachments(&account, &bcc_only, &blobs)?;
    client.submit(&access, ACCOUNT, &recipients_only, &raw_only)?;
    let sent = server.sent_mimes();
    assert_eq!(sent.len(), 2);
    let wire_only = String::from_utf8_lossy(&sent[1]);
    assert!(wire_only.contains("Bcc:"));
    assert!(wire_only.contains("only-blind@example.test"));

    // 3. Redirect (Resent-* headers with different envelope recipients) is rejected fail-closed.
    let mutating_before = server.mutating_requests();
    let original = sample_mime("orig-1", "Original", "Original body");
    let redirect_draft = Draft {
        id: "d-redirect".into(),
        account: ACCOUNT.into(),
        recipients: "new-target@example.test".into(),
        redirect: Some(RedirectSource {
            blob: blobs.put(&original)?,
            subject: "Original".into(),
            from: "sender@example.test".into(),
        }),
        ..Draft::default()
    };
    let (redirect_raw, redirect_recipients) =
        prepare_redirect(&account, &redirect_draft, &original)?;
    let err = client
        .submit(&access, ACCOUNT, &redirect_recipients, &redirect_raw)
        .err()
        .ok_or("redirect should be rejected before Graph sendMail")?;
    assert_eq!(Client::failure(&err), SubmissionFailure::NotSubmitted);
    assert_eq!(server.mutating_requests(), mutating_before);
    Ok(())
}

#[test]
fn cli_graph_token_loads_as_bearer_and_calendar_token_never_breaks_imap() -> TestResult {
    let creds = MemoryCreds::default();
    let auth = Auth::new(creds.clone());

    // 1. CLI save_login for Transport::Graph stores a transport-bound bearer token.
    let graph_account = Account::microsoft_graph(ACCOUNT)?;
    let mut imap_account = Account::preset(Provider::Microsoft, ACCOUNT)?;
    imap_account.transport = Transport::Imap;

    auth.save_login(&graph_account, SecretString::from("cli-graph-tok"))?;
    let loaded = auth.credentials_for(&graph_account)?;
    assert!(loaded.bearer);
    assert_eq!(loaded.value.expose_secret(), "cli-graph-tok");
    assert_eq!(
        auth.microsoft_graph_token(ACCOUNT, Service::Mail)?
            .expose_secret(),
        "cli-graph-tok"
    );
    assert!(auth.credentials_for(&imap_account).is_err());

    // 2. Microsoft IMAP account + dedicated Microsoft Calendar credential stay isolated.
    let future = time::OffsetDateTime::now_utc().unix_timestamp() + 3600;
    let imap_record = serde_json::json!({
        "provider": "microsoft",
        "resource": "",
        "client_secret": "",
        "password": "",
        "client_id": "11111111-1111-1111-1111-111111111111",
        "access_token": "imap-access-tok",
        "refresh_token": "imap-refresh-tok",
        "expires_at": future,
        "refreshing": false,
        "graph_access_token": "",
        "graph_expires_at": 0
    });
    let cal_record = serde_json::json!({
        "provider": "microsoft-calendar",
        "resource": "graph",
        "client_secret": "",
        "password": "",
        "client_id": "11111111-1111-1111-1111-111111111111",
        "access_token": "cal-graph-tok",
        "refresh_token": "cal-refresh-tok",
        "expires_at": future,
        "refreshing": false,
        "graph_access_token": "cal-graph-tok",
        "graph_expires_at": future
    });
    creds.save(ACCOUNT, &SecretString::from(imap_record.to_string()))?;
    creds.save(
        &calendar_key(Provider::Microsoft, ACCOUNT),
        &SecretString::from(cal_record.to_string()),
    )?;

    let imap_secret = auth.credentials_for(&imap_account)?;
    assert!(imap_secret.bearer);
    assert_eq!(imap_secret.value.expose_secret(), "imap-access-tok");
    let cal_secret = auth.microsoft_graph_token(ACCOUNT, Service::Calendar)?;
    assert_eq!(cal_secret.expose_secret(), "cal-graph-tok");

    // 3. Defense-in-depth: IMAP refuses a Graph-scoped token record.
    let graph_only_record = serde_json::json!({
        "provider": "microsoft",
        "resource": "graph",
        "client_secret": "",
        "password": "",
        "client_id": "11111111-1111-1111-1111-111111111111",
        "access_token": "graph-only-tok",
        "refresh_token": "graph-refresh-tok",
        "expires_at": future,
        "refreshing": false,
        "graph_access_token": "graph-only-tok",
        "graph_expires_at": future
    });
    creds.save(ACCOUNT, &SecretString::from(graph_only_record.to_string()))?;
    assert!(auth.credentials_for(&imap_account).is_err());
    Ok(())
}

#[cfg(not(feature = "read-only"))]
#[test]
fn restored_message_in_outlook_is_marked_stale_and_not_deleted() -> TestResult {
    let server = FakeGraphServer::start("tok-restore")?;
    server.add_message(FakeMessage {
        id: "imm-restore".into(),
        folder_id: "fld-trash".into(),
        is_read: true,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T09:00:00Z".into(),
        raw_mime: sample_mime("r1", "Restored Soon", "Keep me"),
        is_draft: false,
        subject: "Restored Soon".into(),
        body: String::new(),
        attachments: Vec::new(),
    });
    server.add_message(FakeMessage {
        id: "imm-delete".into(),
        folder_id: "fld-trash".into(),
        is_read: true,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T09:01:00Z".into(),
        raw_mime: sample_mime("r2", "Really Delete", "Remove me"),
        is_draft: false,
        subject: "Really Delete".into(),
        body: String::new(),
        attachments: Vec::new(),
    });

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-restore".into())?
        .with_write_access(writable_access()?);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let trash_id = archive.role_mailbox(ACCOUNT, MailboxRole::Trash)?;
    let (upper, _) = archive.deletion_bounds(trash_id, 0, None)?;
    archive.queue_expunge(
        ACCOUNT,
        trash_id,
        "Deleted Items",
        0,
        MailboxRole::Trash,
        DeletionTarget::Through(upper),
    )?;

    // User restores `imm-restore` back to Inbox in Outlook before sync runs.
    server.move_message_server_side("imm-restore", "fld-inbox");

    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    // Restored message must survive in Inbox; untouched Trash message is deleted.
    let restored = server
        .message("imm-restore")
        .ok_or("restored message was mistakenly deleted")?;
    assert_eq!(restored.folder_id, "fld-inbox");
    assert!(server.message("imm-delete").is_none());

    let ops = archive.remote_operations(None)?;
    assert!(ops.iter().any(|op| op.state.as_str() == "stale"));
    assert!(ops.iter().any(|op| op.state.as_str() == "done"));
    Ok(())
}

#[cfg(not(feature = "read-only"))]
#[test]
fn graph_folder_rename_and_delete_succeed_after_sync() -> TestResult {
    let server = FakeGraphServer::start("tok-fldedit")?;
    server.add_folder(FakeFolder {
        id: "fld-projects".into(),
        display_name: "Projects".into(),
        parent_id: None,
        well_known: None,
    });

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-fldedit".into())?
        .with_write_access(writable_access()?);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let projects_id = archive
        .mailboxes()?
        .into_iter()
        .find(|m| m.name == "Projects")
        .ok_or("Projects folder missing")?
        .id;

    // Rename synced Graph folder (epoch=0) without any jmap_accounts row.
    archive.queue_folder_edit(
        ACCOUNT,
        FolderEdit::Rename {
            id: projects_id,
            name: "Roadmap".into(),
        },
    )?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert!(
        server
            .folders()
            .iter()
            .any(|f| f.id == "fld-projects" && f.display_name == "Roadmap")
    );

    // Delete synced Graph folder.
    archive.queue_folder_edit(ACCOUNT, FolderEdit::Delete(projects_id))?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert!(!server.folders().iter().any(|f| f.id == "fld-projects"));
    Ok(())
}

#[cfg(not(feature = "read-only"))]
#[test]
fn graph_draft_attachments_cleanup_and_claim_recovery() -> TestResult {
    let server = FakeGraphServer::start("tok-drafts")?;
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-drafts".into())?
        .with_write_access(writable_access()?);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    // 1. Draft with attachment: uploaded with attachment bytes intact.
    let att_bytes = b"PDF-fake-attachment-payload".to_vec();
    let att_blob = blobs.draft_attachments().put(&att_bytes)?;
    let draft = Draft {
        id: "draft-with-file".into(),
        account: ACCOUNT.into(),
        recipients: "bob@example.test".into(),
        subject: "Proposal".into(),
        body: "See attached".into(),
        attachments: vec![DraftAttachment {
            calendar_reply: false,
            id: "a1".into(),
            name: "proposal.pdf".into(),
            bytes: att_bytes.len() as u64,
            blob: att_blob,
        }],
        ..Draft::default()
    };
    archive.save_draft(&draft)?;

    // 2. Draft with incomplete address stays local rather than dropping recipients.
    let incomplete = Draft {
        id: "draft-incomplete".into(),
        account: ACCOUNT.into(),
        recipients: "bob@".into(),
        subject: "Still typing".into(),
        body: "Work in progress".into(),
        ..Draft::default()
    };
    archive.save_draft(&incomplete)?;

    // 3. Inject a 400 rejection on the first upload attempt; claim must be released.
    server.reject_next_draft_create();
    assert!(
        client
            .sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)
            .is_err()
    );
    // Next sync retries and succeeds!
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let remote_drafts = server.messages_in_folder("fld-drafts");
    assert_eq!(remote_drafts.len(), 1);
    assert_eq!(remote_drafts[0].subject, "Proposal");
    assert_eq!(remote_drafts[0].attachments.len(), 1);
    assert_eq!(remote_drafts[0].attachments[0].1, "proposal.pdf");
    assert_eq!(remote_drafts[0].attachments[0].2, att_bytes);

    // Incomplete draft remains local & dirty (still returned by dirty_draft, not synced).
    let (still_dirty, _) = archive
        .dirty_draft(ACCOUNT, 0)?
        .ok_or("incomplete draft should remain dirty")?;
    assert_eq!(still_dirty.id, "draft-incomplete");
    assert!(
        archive
            .graph_draft_remote(ACCOUNT, "draft-incomplete")?
            .is_none()
    );

    // 4. Discarding the uploaded Graph draft queues remote cleanup and removes it online.
    let remote_id = remote_drafts[0].id.clone();
    archive.discard_draft("draft-with-file")?;
    assert!(!archive.graph_draft_cleanups(ACCOUNT, 10)?.is_empty());
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert!(server.message(&remote_id).is_none());

    // 5. Uncertain create (server commits draft then drops TCP before response):
    // next Drafts delta reconciles it via internetMessageId without duplicating.
    archive.discard_draft("draft-incomplete")?;
    let uncertain = Draft {
        id: "draft-uncertain".into(),
        account: ACCOUNT.into(),
        recipients: "bob@example.test".into(),
        subject: "Uncertain Upload".into(),
        body: "Should reconcile".into(),
        ..Draft::default()
    };
    archive.save_draft(&uncertain)?;
    server.drop_after_next_draft_create();
    assert!(
        client
            .sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)
            .is_err()
    );
    // Sync again: reconciles existing remote draft via internetMessageId.
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    let after_reconcile = server.messages_in_folder("fld-drafts");
    assert_eq!(after_reconcile.len(), 1);
    assert_eq!(after_reconcile[0].subject, "Uncertain Upload");
    assert!(archive.dirty_draft(ACCOUNT, 0)?.is_none());
    assert!(
        archive
            .graph_draft_remote(ACCOUNT, "draft-uncertain")?
            .is_some()
    );
    Ok(())
}

#[cfg(not(feature = "read-only"))]
#[test]
fn outlook_remote_draft_is_imported_into_editable_drafts() -> TestResult {
    let server = FakeGraphServer::start("tok-outlook-draft")?;
    let raw_draft = format!(
        "From: {ACCOUNT}\r\nTo: alice@example.test\r\nCc: carol@example.test\r\nBcc: secret@example.test\r\nSubject: Started in Outlook\r\nMessage-ID: <outlook-draft-1@contoso.test>\r\nDate: Fri, 04 Dec 2026 10:00:00 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nDraft body from Outlook\r\n"
    )
    .into_bytes();
    server.add_message(FakeMessage {
        id: "imm-outlook-draft".into(),
        folder_id: "fld-drafts".into(),
        is_read: true,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T10:00:00Z".into(),
        raw_mime: raw_draft,
        is_draft: true,
        subject: "Started in Outlook".into(),
        body: "Draft body from Outlook".into(),
        attachments: Vec::new(),
    });

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-outlook-draft".into())?
        .with_write_access(writable_access()?);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let drafts = archive.drafts(None, 50)?;
    assert_eq!(drafts.rows.len(), 1);
    let mut loaded = archive
        .draft(&drafts.rows[0].id)?
        .ok_or("imported Outlook draft missing")?;
    assert_eq!(loaded.subject, "Started in Outlook");
    assert!(loaded.recipients.contains("alice@example.test"));
    assert!(loaded.cc.contains("carol@example.test"));
    assert!(loaded.bcc.contains("secret@example.test"));
    assert!(loaded.body.contains("Draft body from Outlook"));
    assert!(archive.dirty_draft(ACCOUNT, 0)?.is_none());

    // Continue editing the imported draft in Moonmail and sync back in place.
    loaded.subject = "Continued in Moonmail".into();
    loaded.body = "Updated body".into();
    archive.save_draft(&loaded)?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert_eq!(
        server
            .message("imm-outlook-draft")
            .ok_or("updated draft missing")?
            .subject,
        "Continued in Moonmail"
    );
    Ok(())
}

#[test]
fn large_folder_resumes_across_sync_passes_without_skipping_later_folders() -> TestResult {
    let server = FakeGraphServer::start("tok-large")?;
    server.set_page_size(1);
    for i in 1..=5 {
        server.add_message(FakeMessage {
            id: format!("imm-big-{i}"),
            folder_id: "fld-inbox".into(),
            is_read: false,
            flagged: false,
            categories: Vec::new(),
            received_at: format!("2026-12-04T10:0{i}:00Z"),
            raw_mime: sample_mime(&format!("big-{i}"), &format!("Big {i}"), "payload"),
            is_draft: false,
            subject: format!("Big {i}"),
            body: String::new(),
            attachments: Vec::new(),
        });
    }
    server.add_message(FakeMessage {
        id: "imm-arch-1".into(),
        folder_id: "fld-archive".into(),
        is_read: true,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T09:00:00Z".into(),
        raw_mime: sample_mime("arch-1", "Archived Item", "archive payload"),
        is_draft: false,
        subject: "Archived Item".into(),
        body: String::new(),
        attachments: Vec::new(),
    });

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client =
        Client::with_base_url(server.base_url(), "tok-large".into())?.with_max_delta_pages(2);

    let count_in = |archive: &Archive, mailbox: i64| -> TestResult<usize> {
        Ok(archive
            .page(
                &MailQuery {
                    mailbox: Some(mailbox),
                    ..MailQuery::default()
                },
                50,
            )?
            .rows
            .len())
    };

    // Pass 1: Inbox processes 2 pages and saves next_link; Archive still syncs!
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    let inbox_id = archive.role_mailbox(ACCOUNT, MailboxRole::Inbox)?;
    let archive_id = archive.role_mailbox(ACCOUNT, MailboxRole::Archive)?;
    assert_eq!(count_in(&archive, inbox_id)?, 2);
    assert_eq!(count_in(&archive, archive_id)?, 1);
    let folders_after_p1 = archive.graph_folder_map(ACCOUNT)?;
    let inbox_state = folders_after_p1
        .iter()
        .find(|f| f.mailbox == inbox_id)
        .ok_or("inbox state missing")?;
    assert!(inbox_state.next_link.is_some());

    // Pass 2: Inbox resumes at pages 3-4.
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert_eq!(count_in(&archive, inbox_id)?, 4);

    // Pass 3: Inbox completes page 5, commits delta_link, clears next_link.
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert_eq!(count_in(&archive, inbox_id)?, 5);
    let folders_after_p3 = archive.graph_folder_map(ACCOUNT)?;
    let inbox_done = folders_after_p3
        .iter()
        .find(|f| f.mailbox == inbox_id)
        .ok_or("inbox done state missing")?;
    assert!(inbox_done.next_link.is_none());
    assert!(inbox_done.delta_link.is_some());
    Ok(())
}

#[cfg(not(feature = "read-only"))]
#[test]
fn draft_cleanup_recovers_after_read_failure_and_uncertain_delete() -> TestResult {
    let server = FakeGraphServer::start("tok-cleanup-retry")?;
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-cleanup-retry".into())?
        .with_write_access(writable_access()?);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    // Upload two drafts, then discard both locally.
    for id in ["cleanup-1", "cleanup-2"] {
        archive.save_draft(&Draft {
            id: id.into(),
            account: ACCOUNT.into(),
            recipients: "bob@example.test".into(),
            subject: id.into(),
            body: "body".into(),
            ..Draft::default()
        })?;
    }
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    let r1 = archive
        .graph_draft_remote(ACCOUNT, "cleanup-1")?
        .ok_or("cleanup-1 remote missing")?;
    let r2 = archive
        .graph_draft_remote(ACCOUNT, "cleanup-2")?
        .ok_or("cleanup-2 remote missing")?;

    archive.discard_draft("cleanup-1")?;
    // 1. Metadata GET fails with 500 before DELETE: cleanup must stay retryable.
    server.fail_next_get_message();
    assert!(
        client
            .sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)
            .is_err()
    );
    assert!(server.message(&r1).is_some());
    assert!(!archive.graph_draft_cleanups(ACCOUNT, 10)?.is_empty());

    // Next sync retries and deletes r1 cleanly.
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert!(server.message(&r1).is_none());
    assert!(archive.graph_draft_cleanups(ACCOUNT, 10)?.is_empty());

    // 2. Uncertain DELETE (server deletes r2 then drops TCP before 204):
    // next sync re-checks metadata (404) and settles the cleanup as done.
    archive.discard_draft("cleanup-2")?;
    server.drop_after_next_delete();
    assert!(
        client
            .sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)
            .is_err()
    );
    assert!(server.message(&r2).is_none());
    assert!(!archive.graph_draft_cleanups(ACCOUNT, 10)?.is_empty());

    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert!(archive.graph_draft_cleanups(ACCOUNT, 10)?.is_empty());
    Ok(())
}

#[cfg(not(feature = "read-only"))]
#[test]
fn recovered_draft_with_attachments_stays_dirty_and_uploads_files() -> TestResult {
    let server = FakeGraphServer::start("tok-recover-att")?;
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-recover-att".into())?
        .with_write_access(writable_access()?);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let file_bytes = b"important-contract-bytes".to_vec();
    let file_blob = blobs.draft_attachments().put(&file_bytes)?;
    archive.save_draft(&Draft {
        id: "draft-att-recover".into(),
        account: ACCOUNT.into(),
        recipients: "bob@example.test".into(),
        subject: "Contract".into(),
        body: "Attached".into(),
        attachments: vec![DraftAttachment {
            calendar_reply: false,
            id: "att-1".into(),
            name: "contract.txt".into(),
            bytes: file_bytes.len() as u64,
            blob: file_blob,
        }],
        ..Draft::default()
    })?;

    // Server commits POST /me/messages then drops connection before attachment upload.
    server.drop_after_next_draft_create();
    assert!(
        client
            .sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)
            .is_err()
    );
    assert_eq!(server.messages_in_folder("fld-drafts").len(), 1);
    assert!(
        server.messages_in_folder("fld-drafts")[0]
            .attachments
            .is_empty()
    );

    // Pass 2: reconciles remote_uid via internetMessageId, keeping dirty=1 because
    // the draft has attachments that were not uploaded yet.
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert!(
        archive
            .graph_draft_remote(ACCOUNT, "draft-att-recover")?
            .is_some()
    );
    assert!(archive.dirty_draft(ACCOUNT, 0)?.is_some());

    // Pass 3: updates the SAME remote draft in place and uploads its attachment.
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    let drafts = server.messages_in_folder("fld-drafts");
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].attachments.len(), 1);
    assert_eq!(drafts[0].attachments[0].1, "contract.txt");
    assert_eq!(drafts[0].attachments[0].2, file_bytes);
    assert!(archive.dirty_draft(ACCOUNT, 0)?.is_none());
    Ok(())
}

#[cfg(not(feature = "read-only"))]
#[test]
fn outlook_draft_edits_refresh_clean_draft_and_preserve_dirty_local_edits() -> TestResult {
    let server = FakeGraphServer::start("tok-outlook-edit")?;
    let v1_mime = format!(
        "From: {ACCOUNT}\r\nTo: alice@example.test\r\nSubject: Draft v1\r\nMessage-ID: <od-edit@contoso.test>\r\nDate: Fri, 04 Dec 2026 10:00:00 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nVersion 1 body\r\n"
    )
    .into_bytes();
    server.add_message(FakeMessage {
        id: "imm-od-edit".into(),
        folder_id: "fld-drafts".into(),
        is_read: true,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T10:00:00Z".into(),
        raw_mime: v1_mime,
        is_draft: true,
        subject: "Draft v1".into(),
        body: "Version 1 body".into(),
        attachments: Vec::new(),
    });

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-outlook-edit".into())?
        .with_write_access(writable_access()?);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let draft_id = archive.drafts(None, 50)?.rows[0].id.clone();
    let d1 = archive.draft(&draft_id)?.ok_or("v1 draft missing")?;
    assert_eq!(d1.subject, "Draft v1");
    assert!(d1.body.contains("Version 1 body"));
    let initial_work = archive.index_work(50)?;
    if let Some(last) = initial_work.last() {
        archive.acknowledge_index(last.sequence)?;
    }

    // 1. User edits the draft in Outlook (same ImmutableId, new changeKey & MIME):
    // clean local draft, derived message metadata/addresses, and search journal
    // all refresh in place.
    let v2_mime = format!(
        "From: {ACCOUNT}\r\nTo: alice@example.test, bob@example.test\r\nCc: carol@example.test\r\nSubject: Draft v2 from Outlook\r\nMessage-ID: <od-edit@contoso.test>\r\nDate: Fri, 04 Dec 2026 10:05:00 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nVersion 2 edited in Outlook\r\n"
    )
    .into_bytes();
    server.edit_draft_server_side("imm-od-edit", v2_mime);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let mut d2 = archive.draft(&draft_id)?.ok_or("v2 draft missing")?;
    assert_eq!(d2.subject, "Draft v2 from Outlook");
    assert!(d2.recipients.contains("bob@example.test"));
    assert!(d2.cc.contains("carol@example.test"));
    assert!(d2.body.contains("Version 2 edited in Outlook"));
    assert!(archive.dirty_draft(ACCOUNT, 0)?.is_none());

    // Verify derived metadata (To/Cc/subject/body) and search `changes` journal updated.
    let refreshed_work = archive.index_work(50)?;
    assert_eq!(refreshed_work.len(), 1);
    assert_eq!(refreshed_work[0].document.subject, "Draft v2 from Outlook");
    assert!(refreshed_work[0].document.to.contains("bob@example.test"));
    assert!(refreshed_work[0].document.cc.contains("carol@example.test"));
    assert!(
        refreshed_work[0]
            .document
            .body
            .contains("Version 2 edited in Outlook")
    );

    // 2. Local dirty edit is preserved even if Outlook also changed remotely
    // (tested in read-only mode so flush_drafts does not upload first).
    d2.subject = "Local Unsaved Edit".into();
    d2.body = "Local text".into();
    archive.save_draft(&d2)?;
    let v3_mime = format!(
        "From: {ACCOUNT}\r\nTo: alice@example.test\r\nSubject: Outlook v3\r\nMessage-ID: <od-edit@contoso.test>\r\nDate: Fri, 04 Dec 2026 10:10:00 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nOutlook v3 body\r\n"
    )
    .into_bytes();
    server.edit_draft_server_side("imm-od-edit", v3_mime);
    let ro_client = Client::with_base_url(server.base_url(), "tok-outlook-edit".into())?;
    ro_client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let preserved = archive.draft(&draft_id)?.ok_or("dirty draft missing")?;
    assert_eq!(preserved.subject, "Local Unsaved Edit");
    assert_eq!(preserved.body, "Local text");
    Ok(())
}
