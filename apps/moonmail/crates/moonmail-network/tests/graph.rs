//! Offline fake-server conformance suite for native Microsoft Graph mail,
//! submission, SMTP-AUTH-off fallback, AdminConsent blocks, and read-only safety.
#[path = "graph/conformance_extras.rs"]
mod conformance_extras;
#[path = "graph/fake_server.rs"]
mod fake_server;

use {
    fake_server::{FakeFolder, FakeGraphServer, FakeMessage},
    moonmail_core::{BlobStore, MailQuery, MailRepository, MailboxRole},
    moonmail_network::{
        Account, Auth, AuthError, BlockedError, BlockedReason, CredentialStore, Error, LiveAccount,
        LiveStatus, SecretString, Service, ServiceBlockTracker, Submission, SubmissionFailure,
        SubmitError, WriteAccess,
        graph::{Client, GraphDraft, GraphError},
        send_smtp_with_graph_fallback,
    },
    moonmail_store::{Archive, Draft, FileBlobs, FolderEdit, MoveTarget},
    std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
        time::{Duration, Instant},
    },
};

const ACCOUNT: &str = "alex@contoso.test";
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn sample_mime(id: &str, subject: &str, body: &str) -> Vec<u8> {
    format!(
        "From: Sender <sender@example.test>\r\nTo: {ACCOUNT}\r\nSubject: {subject}\r\nMessage-ID: <{id}@example.test>\r\nDate: Fri, 04 Dec 2026 10:00:00 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

fn outgoing_mime(id: &str, to: &str, subject: &str, body: &str) -> Vec<u8> {
    format!(
        "From: {ACCOUNT}\r\nTo: {to}\r\nSubject: {subject}\r\nMessage-ID: <{id}@contoso.test>\r\nDate: Fri, 04 Dec 2026 10:00:00 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

fn writable_access() -> moonmail_network::Result<WriteAccess> {
    Account::microsoft_graph(ACCOUNT)?.write_access()
}

#[test]
fn folder_hierarchy_well_known_roles_and_rename_preserve_local_ids() -> TestResult {
    let server = FakeGraphServer::start("tok-folders")?;
    server.add_folder(FakeFolder {
        id: "fld-work".into(),
        display_name: "Work".into(),
        parent_id: None,
        well_known: None,
    });
    server.add_folder(FakeFolder {
        id: "fld-proj".into(),
        display_name: "Q4/Planning".into(),
        parent_id: Some("fld-work".into()),
        well_known: None,
    });

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-folders".into())?;
    client.check_connection()?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let mailboxes = archive.mailboxes()?;
    let role_of = |name: &str| {
        mailboxes
            .iter()
            .find(|m| m.name == name)
            .and_then(|m| m.role)
    };
    assert_eq!(role_of("Inbox"), Some(MailboxRole::Inbox));
    assert_eq!(role_of("Drafts"), Some(MailboxRole::Drafts));
    assert_eq!(role_of("Sent Items"), Some(MailboxRole::Sent));
    assert_eq!(role_of("Deleted Items"), Some(MailboxRole::Trash));
    assert_eq!(role_of("Junk Email"), Some(MailboxRole::Junk));
    assert_eq!(role_of("Archive"), Some(MailboxRole::Archive));
    let nested = mailboxes
        .iter()
        .find(|m| m.name == "Work/Q4%2FPlanning")
        .ok_or("nested child folder missing")?;
    let nested_id = nested.id;

    // Renaming on the server preserves the local mailbox ID across syncs.
    server.rename_folder_server_side("fld-proj", "Q4-Done");
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    let renamed = archive
        .mailboxes()?
        .into_iter()
        .find(|m| m.name == "Work/Q4-Done")
        .ok_or("renamed child folder missing")?;
    assert_eq!(renamed.id, nested_id);
    Ok(())
}

#[test]
fn delta_sync_pagination_raw_value_mime_and_removals() -> TestResult {
    let server = FakeGraphServer::start("tok-delta")?;
    server.set_page_size(1);
    let raw1 = sample_mime("m1", "First Graph Mail", "Byte-exact body 1\r\nLine 2");
    let raw2 = sample_mime("m2", "Second Graph Mail", "Byte-exact body 2");
    server.add_message(FakeMessage {
        id: "imm-1".into(),
        folder_id: "fld-inbox".into(),
        is_read: false,
        flagged: true,
        categories: vec!["Finance".into()],
        received_at: "2026-12-04T10:00:00Z".into(),
        raw_mime: raw1.clone(),
        is_draft: false,
        subject: "First Graph Mail".into(),
        body: String::new(),
        attachments: Vec::new(),
    });
    server.add_message(FakeMessage {
        id: "imm-2".into(),
        folder_id: "fld-inbox".into(),
        is_read: true,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T11:00:00Z".into(),
        raw_mime: raw2.clone(),
        is_draft: false,
        subject: "Second Graph Mail".into(),
        body: String::new(),
        attachments: Vec::new(),
    });

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-delta".into())?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    // Verify byte-exact original MIME stored in BlobStore.
    let m1_id = archive
        .graph_message(ACCOUNT, "imm-1")?
        .ok_or("imm-1 missing")?;
    let m2_id = archive
        .graph_message(ACCOUNT, "imm-2")?
        .ok_or("imm-2 missing")?;
    assert_eq!(blobs.get(&archive.message_blob(m1_id)?)?, raw1);
    assert_eq!(blobs.get(&archive.message_blob(m2_id)?)?, raw2);
    let detail1 = archive.detail(m1_id)?;
    assert!(detail1.summary.unread);
    assert!(detail1.summary.starred);
    assert_eq!(server.value_fetches(), 2);

    // Incremental delta: remove imm-2 and add imm-3.
    let raw3 = sample_mime("m3", "Third Graph Mail", "Incremental body 3");
    server.remove_message_server_side("imm-2");
    server.add_message(FakeMessage {
        id: "imm-3".into(),
        folder_id: "fld-inbox".into(),
        is_read: false,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T12:00:00Z".into(),
        raw_mime: raw3.clone(),
        is_draft: false,
        subject: "Third Graph Mail".into(),
        body: String::new(),
        attachments: Vec::new(),
    });
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    // Only imm-3 was fetched via /$value; imm-1 was not re-downloaded.
    assert_eq!(server.value_fetches(), 3);
    let inbox = archive.role_mailbox(ACCOUNT, MailboxRole::Inbox)?;
    let rows = archive
        .page(
            &MailQuery {
                mailbox: Some(inbox),
                ..MailQuery::default()
            },
            50,
        )?
        .rows;
    let subjects: Vec<&str> = rows.iter().map(|r| r.subject.as_str()).collect();
    assert!(subjects.contains(&"First Graph Mail"));
    assert!(subjects.contains(&"Third Graph Mail"));
    assert!(!subjects.contains(&"Second Graph Mail"));
    Ok(())
}

#[test]
fn immutable_id_move_keeps_identity_and_skips_mime_redownload() -> TestResult {
    let server = FakeGraphServer::start("tok-move")?;
    let raw = sample_mime("m-move", "Move Me", "Stable immutable content");
    server.add_message(FakeMessage {
        id: "imm-stable-42".into(),
        folder_id: "fld-inbox".into(),
        is_read: false,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T10:00:00Z".into(),
        raw_mime: raw,
        is_draft: false,
        subject: "Move Me".into(),
        body: String::new(),
        attachments: Vec::new(),
    });

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-move".into())?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let before_id = archive
        .graph_message(ACCOUNT, "imm-stable-42")?
        .ok_or("message missing")?;
    assert_eq!(server.value_fetches(), 1);

    // Move message on the server; ImmutableId stays identical.
    server.move_message_server_side("imm-stable-42", "fld-archive");
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    // No re-download of /$value and same local MessageId now lives in Archive only.
    assert_eq!(server.value_fetches(), 1);
    assert_eq!(
        archive.graph_message(ACCOUNT, "imm-stable-42")?,
        Some(before_id)
    );
    let inbox = archive.role_mailbox(ACCOUNT, MailboxRole::Inbox)?;
    let arch = archive.role_mailbox(ACCOUNT, MailboxRole::Archive)?;
    let in_inbox = archive
        .page(
            &MailQuery {
                mailbox: Some(inbox),
                ..MailQuery::default()
            },
            50,
        )?
        .rows;
    let in_arch = archive
        .page(
            &MailQuery {
                mailbox: Some(arch),
                ..MailQuery::default()
            },
            50,
        )?
        .rows;
    assert!(in_inbox.is_empty());
    assert_eq!(in_arch.len(), 1);
    assert_eq!(in_arch[0].id, before_id);
    Ok(())
}

#[test]
fn cursor_expiry_410_and_sync_state_not_found_trigger_full_resync() -> TestResult {
    let server = FakeGraphServer::start("tok-expire")?;
    server.add_message(FakeMessage {
        id: "imm-a".into(),
        folder_id: "fld-inbox".into(),
        is_read: false,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T10:00:00Z".into(),
        raw_mime: sample_mime("a", "Stay", "Still here"),
        is_draft: false,
        subject: "Stay".into(),
        body: String::new(),
        attachments: Vec::new(),
    });
    server.add_message(FakeMessage {
        id: "imm-b".into(),
        folder_id: "fld-inbox".into(),
        is_read: false,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T10:05:00Z".into(),
        raw_mime: sample_mime("b", "Vanish", "Will vanish"),
        is_draft: false,
        subject: "Vanish".into(),
        body: String::new(),
        attachments: Vec::new(),
    });

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-expire".into())?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    // Expire cursor with HTTP 410 Gone and delete imm-b silently.
    server.remove_message_server_side("imm-b");
    server.expire_next_delta_with_410();
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let inbox = archive.role_mailbox(ACCOUNT, MailboxRole::Inbox)?;
    let rows = archive
        .page(
            &MailQuery {
                mailbox: Some(inbox),
                ..MailQuery::default()
            },
            50,
        )?
        .rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].subject, "Stay");

    // Now expire cursor with HTTP 400 syncStateNotFound and add imm-c.
    server.add_message(FakeMessage {
        id: "imm-c".into(),
        folder_id: "fld-inbox".into(),
        is_read: true,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T10:10:00Z".into(),
        raw_mime: sample_mime("c", "Recovered", "After syncStateNotFound"),
        is_draft: false,
        subject: "Recovered".into(),
        body: String::new(),
        attachments: Vec::new(),
    });
    server.expire_next_delta_with_sync_state_not_found();
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    let rows = archive
        .page(
            &MailQuery {
                mailbox: Some(inbox),
                ..MailQuery::default()
            },
            50,
        )?
        .rows;
    assert_eq!(rows.len(), 2);
    Ok(())
}

#[test]
fn retry_after_429_503_and_concurrency_cap_are_enforced() -> TestResult {
    let server = FakeGraphServer::start("tok-throttle")?;
    server.set_value_delay(Duration::from_millis(25));
    for i in 0..8 {
        server.add_message(FakeMessage {
            id: format!("imm-bulk-{i}"),
            folder_id: "fld-inbox".into(),
            is_read: false,
            flagged: false,
            categories: Vec::new(),
            received_at: "2026-12-04T10:00:00Z".into(),
            raw_mime: sample_mime(&format!("b{i}"), &format!("Bulk {i}"), "payload"),
            is_draft: false,
            subject: format!("Bulk {i}"),
            body: String::new(),
            attachments: Vec::new(),
        });
    }

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = Client::with_base_url(server.base_url(), "tok-throttle".into())?
        .with_retry_policy(3, Duration::from_secs(2));

    // Inject two 429s with Retry-After: 0, then verify sync succeeds.
    server.throttle_next(2, 429, 0);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert!(
        server.max_in_flight() <= moonmail_network::graph::MAX_CONCURRENT_REQUESTS,
        "exceeded Graph concurrency cap: {}",
        server.max_in_flight()
    );

    // Inject a 503 with Retry-After exceeding cap -> surfaces Throttled with retry_after.
    server.throttle_next(1, 503, 120);
    let err = client
        .check_connection()
        .err()
        .ok_or("expected Throttled error")?;
    assert!(matches!(
        err,
        GraphError::Throttled {
            retry_after: Some(d)
        } if d == Duration::from_secs(120)
    ));
    Ok(())
}

#[cfg(not(feature = "read-only"))]
#[test]
fn graph_writes_flags_categories_moves_copies_folders_drafts_deletes_and_send() -> TestResult {
    let server = FakeGraphServer::start("tok-write")?;
    server.add_message(FakeMessage {
        id: "imm-edit".into(),
        folder_id: "fld-inbox".into(),
        is_read: false,
        flagged: false,
        categories: vec!["Existing".into()],
        received_at: "2026-12-04T10:00:00Z".into(),
        raw_mime: sample_mime("edit", "Editable", "Body"),
        is_draft: false,
        subject: "Editable".into(),
        body: String::new(),
        attachments: Vec::new(),
    });
    server.add_message(FakeMessage {
        id: "imm-trash".into(),
        folder_id: "fld-trash".into(),
        is_read: true,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T09:00:00Z".into(),
        raw_mime: sample_mime("trash", "Delete Me", "Old trash"),
        is_draft: false,
        subject: "Delete Me".into(),
        body: String::new(),
        attachments: Vec::new(),
    });

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let mut client = Client::with_base_url(server.base_url(), "tok-write".into())?
        .with_write_access(writable_access()?);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    // Queue flag, keyword/category, move, folder create, permanent deletion, and draft upload.
    let edit_id = archive
        .graph_message(ACCOUNT, "imm-edit")?
        .ok_or("imm-edit missing")?;
    let trash_id = archive
        .graph_message(ACCOUNT, "imm-trash")?
        .ok_or("imm-trash missing")?;
    let inbox = archive.role_mailbox(ACCOUNT, MailboxRole::Inbox)?;
    let arch = archive.role_mailbox(ACCOUNT, MailboxRole::Archive)?;
    let trash = archive.role_mailbox(ACCOUNT, MailboxRole::Trash)?;

    archive.set_flags(&[edit_id], "seen", true)?;
    archive.set_flags(&[edit_id], "flagged", true)?;
    archive.set_keywords(&[edit_id], "urgent", true)?;
    archive.queue_moves(&[edit_id], Some(inbox), MoveTarget::Folder(arch))?;
    let (upper, _) = archive.deletion_bounds(trash, 0, Some(trash_id))?;
    archive.queue_expunge(
        ACCOUNT,
        trash,
        "Deleted Items",
        0,
        MailboxRole::Trash,
        moonmail_store::DeletionTarget::Through(upper),
    )?;
    let draft = Draft {
        id: "draft-1".into(),
        account: ACCOUNT.into(),
        recipients: "bob@example.test".into(),
        subject: "Draft Subject".into(),
        body: "Draft body text".into(),
        ..Draft::default()
    };
    archive.save_draft(&draft)?;

    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    // Queue folder create after pending moves have settled (store enforces move/folder ordering).
    archive.queue_folder_edit(ACCOUNT, FolderEdit::Create("Projects".into()))?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let updated = server.message("imm-edit").ok_or("imm-edit disappeared")?;
    assert!(updated.is_read);
    assert!(updated.flagged);
    assert!(updated.categories.iter().any(|c| c == "urgent"));
    assert_eq!(updated.folder_id, "fld-archive");
    assert!(server.message("imm-trash").is_none());
    assert!(
        server
            .folders()
            .iter()
            .any(|f| f.display_name == "Projects")
    );
    let remote_draft_id = archive
        .graph_draft_remote(ACCOUNT, "draft-1")?
        .ok_or("draft not uploaded")?;
    assert_eq!(
        server
            .message(&remote_draft_id)
            .ok_or("draft missing")?
            .subject,
        "Draft Subject"
    );

    // Direct copy + draft update + /me/sendMail behind &WriteAccess.
    let access = writable_access()?;
    let copy_id = client.copy_message(&access, "imm-edit", "fld-inbox")?;
    assert_eq!(
        server.message(&copy_id).ok_or("copy missing")?.folder_id,
        "fld-inbox"
    );
    client.update_draft(
        &access,
        &remote_draft_id,
        &GraphDraft {
            subject: "Updated Draft".into(),
            body: "New body".into(),
            ..GraphDraft::default()
        },
    )?;
    assert_eq!(
        server
            .message(&remote_draft_id)
            .ok_or("updated draft missing")?
            .subject,
        "Updated Draft"
    );

    let outgoing = outgoing_mime(
        "out-1",
        "bob@example.test",
        "Sent via Graph",
        "Hello Graph sendMail",
    );
    client.submit(&access, ACCOUNT, &["bob@example.test".into()], &outgoing)?;
    assert_eq!(server.sent_mimes(), vec![outgoing]);
    Ok(())
}

#[cfg(not(feature = "read-only"))]
#[test]
fn smtp_535_5_7_139_falls_back_to_graph_without_double_send() -> TestResult {
    let server = FakeGraphServer::start("tok-fallback")?;
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let mut account = Account::preset(moonmail_network::Provider::Microsoft, ACCOUNT)?;
    account.transport = moonmail_network::Transport::Imap;
    account.sent_copy = moonmail_network::SentCopy::Append;

    // Helper submission simulating exact SMTP replies.
    struct MockSmtp(fn() -> Result<(), SubmitError>);
    impl Submission for MockSmtp {
        type Error = SubmitError;
        fn failure(error: &SubmitError) -> SubmissionFailure {
            moonmail_network::SmtpSubmission::failure(error)
        }
        fn submit(
            &mut self,
            _access: &WriteAccess,
            _sender: &str,
            _recipients: &[String],
            _raw: &[u8],
        ) -> Result<(), SubmitError> {
            (self.0)()
        }
    }

    // 1. SMTP 535 5.7.139 (SmtpAuthOff, before DATA) -> Graph fallback succeeds, no IMAP append.
    let raw1 = outgoing_mime(
        "fb-1",
        "bob@example.test",
        "Fallback OK",
        "Sent via Graph fallback",
    );
    let blob1 = blobs.put(&raw1)?;
    let draft1 = Draft {
        id: "fb-draft-1".into(),
        account: ACCOUNT.into(),
        recipients: "bob@example.test".into(),
        subject: "Fallback OK".into(),
        body: "Sent via Graph fallback".into(),
        ..Draft::default()
    };
    archive.save_draft(&draft1)?;
    let id1 = archive.queue_with_message_id(
        &draft1,
        ACCOUNT,
        &blob1,
        &["bob@example.test".into()],
        Some("fb-1@example.test"),
    )?;
    let imap_called = Arc::new(AtomicUsize::new(0));
    let imap_counter = Arc::clone(&imap_called);
    let mut smtp_off = MockSmtp(|| Err(SubmitError::Blocked(BlockedError::smtp_auth_off())));
    send_smtp_with_graph_fallback(
        &archive,
        &account,
        id1,
        &blobs,
        &mut smtp_off,
        || {
            Ok(
                Client::with_base_url(server.base_url(), "tok-fallback".into())?
                    .with_write_access(writable_access()?),
            )
        },
        || {
            imap_counter.fetch_add(1, Ordering::AcqRel);
            Err(Error::Invalid(
                "IMAP should not be called on Graph fallback",
            ))
        },
    )?;
    assert_eq!(server.sent_mimes(), vec![raw1]);
    assert_eq!(imap_called.load(Ordering::Acquire), 0);
    assert_eq!(archive.outbox_item(id1)?.state.as_str(), "sent");

    // 2. Post-DATA uncertain SMTP error (SubmitError::Unknown) MUST NEVER fall back to Graph.
    let raw2 = sample_mime("fb-2", "No Double Send", "Never resend");
    let blob2 = blobs.put(&raw2)?;
    let draft2 = Draft {
        id: "fb-draft-2".into(),
        account: ACCOUNT.into(),
        recipients: "bob@example.test".into(),
        subject: "No Double Send".into(),
        body: "Never resend".into(),
        ..Draft::default()
    };
    archive.save_draft(&draft2)?;
    let id2 = archive.queue_with_message_id(
        &draft2,
        ACCOUNT,
        &blob2,
        &["bob@example.test".into()],
        Some("fb-2@example.test"),
    )?;
    let mut smtp_unknown = MockSmtp(|| Err(SubmitError::Unknown(mail_send::Error::Timeout)));
    let res = send_smtp_with_graph_fallback(
        &archive,
        &account,
        id2,
        &blobs,
        &mut smtp_unknown,
        || panic!("Graph fallback must never be invoked on post-DATA Unknown error"),
        || Err(Error::Invalid("unused")),
    );
    assert!(res.is_err());
    assert_eq!(server.sent_mimes().len(), 1);
    assert_eq!(archive.outbox_item(id2)?.state.as_str(), "unknown");
    Ok(())
}

#[test]
fn admin_consent_aadsts65001_blocks_only_affected_service_without_retry_loop() -> TestResult {
    // 1. Offline fake Microsoft OAuth token endpoint returning AADSTS65001.
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let token_url = format!("http://{}/oauth2/v2.0/token", listener.local_addr()?);
    let oauth_thread = thread::spawn(move || -> std::io::Result<()> {
        let (mut stream, _) = listener.accept()?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        while reader.read_line(&mut line)? > 0 {
            if line == "\r\n" {
                break;
            }
            line.clear();
        }
        let body = r#"{"error":"invalid_grant","suberror":"consent_required","error_codes":[65001],"error_description":"AADSTS65001: The user or administrator has not consented to use the application."}"#;
        write!(
            stream,
            "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )?;
        Ok(())
    });

    struct MemStore(Mutex<Option<String>>);
    impl CredentialStore for MemStore {
        type Error = std::io::Error;
        type Guard = ();
        fn lock(&self, _: &str) -> Result<Self::Guard, Self::Error> {
            Ok(())
        }
        fn load(&self, _: &str) -> Result<Option<SecretString>, Self::Error> {
            Ok(self
                .0
                .lock()
                .map_err(|_| std::io::Error::other("poison"))?
                .clone()
                .map(Into::into))
        }
        fn save(&self, _: &str, value: &SecretString) -> Result<(), Self::Error> {
            use moonmail_network::ExposeSecret;
            *self.0.lock().map_err(|_| std::io::Error::other("poison"))? =
                Some(value.expose_secret().to_owned());
            Ok(())
        }
        fn delete(&self, _: &str) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    let initial_record = serde_json::json!({
        "provider": "microsoft",
        "resource": "graph",
        "client_id": "11111111-2222-3333-4444-555555555555",
        "password": "",
        "access_token": "expired",
        "refresh_token": "rt-valid",
        "expires_at": 0,
        "refreshing": false
    })
    .to_string();
    let auth = Auth::new(MemStore(Mutex::new(Some(initial_record))));
    let err = auth
        .refresh_microsoft_graph_with_endpoint(ACCOUNT, Service::Calendar, &token_url)
        .err()
        .ok_or("expected AdminConsent block")?;
    oauth_thread.join().map_err(|_| "oauth thread panicked")??;

    let AuthError::Blocked(block) = err else {
        return Err(format!("expected AuthError::Blocked, got {err:?}").into());
    };
    assert_eq!(block.service, Service::Calendar);
    assert_eq!(block.reason, BlockedReason::AdminConsent);
    assert_eq!(
        block.help_url.as_deref(),
        Some(
            "https://login.microsoftonline.com/common/adminconsent?client_id=11111111-2222-3333-4444-555555555555"
        )
    );

    // ServiceBlockTracker pauses ONLY Calendar; Mail and Submit remain unblocked.
    let tracker = ServiceBlockTracker::new();
    tracker.record(ACCOUNT, block);
    assert!(tracker.is_blocked(ACCOUNT, Service::Calendar));
    assert!(!tracker.is_blocked(ACCOUNT, Service::Mail));
    assert!(!tracker.is_blocked(ACCOUNT, Service::Submit));

    // 2. LiveAccount pauses Graph Mail on AdminConsent without infinite retry loops.
    let server = FakeGraphServer::start("tok-blocked")?;
    server.set_forbid_all(true);
    let base = server.base_url().to_owned();
    let dir = tempfile::tempdir()?;
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_worker = Arc::clone(&attempts);
    let live =
        LiveAccount::start_graph_with(dir.path().to_owned(), ACCOUNT.into(), 5, move || {
            attempts_worker.fetch_add(1, Ordering::AcqRel);
            Ok(Client::with_base_url(&base, "tok-blocked".into())?)
        })?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_paused_block = false;
    while Instant::now() < deadline {
        for status in live.events() {
            if let LiveStatus::Error { error, retry } = status
                && retry.is_none()
                && error
                    .blocked()
                    .is_some_and(|b| b.reason == BlockedReason::AdminConsent)
            {
                saw_paused_block = true;
            }
        }
        if saw_paused_block {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert!(
        saw_paused_block,
        "worker did not emit paused AdminConsent block"
    );
    live.flush();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(
        attempts.load(Ordering::Acquire),
        1,
        "blocked service must not enter a retry loop"
    );
    Ok(())
}

#[test]
fn read_only_write_tripwire_sends_zero_mutating_requests_and_records_dry_runs() -> TestResult {
    let server = FakeGraphServer::start("tok-ro")?;
    server.add_message(FakeMessage {
        id: "imm-ro-1".into(),
        folder_id: "fld-inbox".into(),
        is_read: false,
        flagged: false,
        categories: Vec::new(),
        received_at: "2026-12-04T10:00:00Z".into(),
        raw_mime: sample_mime("ro-1", "Read Only Mail", "Untouched on server"),
        is_draft: false,
        subject: "Read Only Mail".into(),
        body: String::new(),
        attachments: Vec::new(),
    });

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let mut account = Account::microsoft_graph(ACCOUNT)?;
    account.read_only = true;
    assert!(account.write_access().is_err());

    // Client created without WriteAccess (as `Client::connect` does for read_only accounts).
    let client = Client::with_base_url(server.base_url(), "tok-ro".into())?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    // Queue local changes: flag, keyword, move, and dirty draft (folder edits cannot coexist with pending moves).
    let msg_id = archive
        .graph_message(ACCOUNT, "imm-ro-1")?
        .ok_or("imm-ro-1 missing")?;
    let inbox = archive.role_mailbox(ACCOUNT, MailboxRole::Inbox)?;
    let arch = archive.role_mailbox(ACCOUNT, MailboxRole::Archive)?;
    archive.set_flags(&[msg_id], "seen", true)?;
    archive.set_keywords(&[msg_id], "followup", true)?;
    archive.queue_moves(&[msg_id], Some(inbox), MoveTarget::Folder(arch))?;
    archive.save_draft(&Draft {
        id: "ro-draft".into(),
        account: ACCOUNT.into(),
        subject: "Held Draft".into(),
        body: "Never uploaded".into(),
        ..Draft::default()
    })?;

    // Sync again: ZERO mutating HTTP requests may reach the fake server!
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert_eq!(
        server.mutating_requests(),
        0,
        "read-only Graph client sent a mutating HTTP request"
    );
    assert!(
        !server.message("imm-ro-1").ok_or("missing")?.is_read,
        "server message was mutated"
    );
    let dry_runs = archive.dry_runs(100)?;
    assert!(
        dry_runs.len() >= 4,
        "expected held-back changes to be recorded in dry_run log, got {}",
        dry_runs.len()
    );

    // Also verify a queued folder edit on a read-only account sends zero mutations.
    for op in archive.move_operations()? {
        archive.cancel_move(op.id)?;
    }
    archive.queue_folder_edit(ACCOUNT, FolderEdit::Create("BlockedFolder".into()))?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert_eq!(server.mutating_requests(), 0);
    Ok(())
}
