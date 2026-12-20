//! Offline conformance suite for the native Gmail REST v1 backend.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/fake_gmail.rs"]
mod fake_gmail;

use {
    fake_gmail::{FakeGmailServer, FakeMessage},
    moonmail_core::{BlobStore, MailQuery, MailRepository, MailboxRole},
    moonmail_network::{
        Account, Error, Provider, SecretString, SentCopy, Submission, Transport, WriteAccess,
        gmail_rest::{
            Client, GmailError, GmailSubmission, Lane, QuotaLimiter, SingleFlightToken, SyncConfig,
            TokenProvider,
        },
    },
    moonmail_store::{Archive, FileBlobs},
    std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ACCOUNT: &str = "alice@gmail.com";

fn gmail_account(read_only: bool) -> Account {
    let mut account = Account::preset(Provider::Google, ACCOUNT).unwrap();
    account.transport = Transport::GmailRest;
    account.sent_copy = SentCopy::Server;
    account.read_only = read_only;
    account
}

fn write_access() -> moonmail_network::Result<WriteAccess> {
    gmail_account(false).write_access()
}

fn now_ms() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp() * 1000
}

fn sample_mime(from: &str, to: &str, subject: &str, msg_id: &str, body: &str) -> Vec<u8> {
    format!(
        "From: {from}\r\nTo: {to}\r\nSubject: {subject}\r\nDate: Sat, 19 Dec 2026 12:00:00 +0000\r\nMessage-ID: <{msg_id}>\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

fn fast_client(server: &FakeGmailServer, token: &str) -> Client {
    Client::with_components(
        &server.base_url(),
        Arc::new(SingleFlightToken::from_static(SecretString::from(token))),
        Arc::new(QuotaLimiter::with_rate(6_000.0, 6_000.0)),
    )
    .unwrap()
}

#[test]
fn initial_windowed_sync_maps_special_use_labels_and_deduplicates_multi_label_bodies() -> TestResult
{
    let server = FakeGmailServer::start(ACCOUNT, "tok-1");
    let now = now_ms();
    let old_ms = now - 45 * 86_400 * 1000;
    {
        let mut st = server.lock();
        st.add_user_label("Label_work", "Work/Projects");
        // Recent message carrying multiple labels (INBOX, STARRED, Work/Projects) + UNREAD.
        st.add_message(
            FakeMessage {
                id: "18c1000000000001".into(),
                thread_id: "18c1000000000099".into(),
                label_ids: vec![
                    "INBOX".into(),
                    "STARRED".into(),
                    "UNREAD".into(),
                    "Label_work".into(),
                ],
                internal_date_ms: now - 3600 * 1000,
                snippet: "Quarterly roadmap update".into(),
                raw: sample_mime(
                    "Bob <bob@example.test>",
                    ACCOUNT,
                    "Roadmap Q4",
                    "roadmap-1@example.test",
                    "Exact body bytes for Q4 roadmap.",
                ),
            },
            false,
        );
        // Old message outside a 14-day sync window.
        st.add_message(
            FakeMessage {
                id: "18c1000000000002".into(),
                thread_id: "18c1000000000098".into(),
                label_ids: vec!["INBOX".into()],
                internal_date_ms: old_ms,
                snippet: "Ancient note".into(),
                raw: sample_mime(
                    "Carol <carol@example.test>",
                    ACCOUNT,
                    "Old Note",
                    "old-1@example.test",
                    "Outside window.",
                ),
            },
            false,
        );
    }

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = fast_client(&server, "tok-1");

    client.sync_with_config(
        ACCOUNT,
        &mut archive,
        &blobs,
        SyncConfig { window_days: 14 },
        |_| {},
        || false,
    )?;

    // Verify SPECIAL-USE mapping for INBOX, Sent, Drafts, Spam, Trash, Starred, All Mail, and user label.
    let mailboxes = archive.mailboxes()?;
    let role_of = |name: &str| {
        mailboxes
            .iter()
            .find(|m| m.name == name)
            .and_then(|m| m.role)
    };
    assert_eq!(role_of("INBOX"), Some(MailboxRole::Inbox));
    assert_eq!(role_of("Sent"), Some(MailboxRole::Sent));
    assert_eq!(role_of("Drafts"), Some(MailboxRole::Drafts));
    assert_eq!(role_of("Spam"), Some(MailboxRole::Junk));
    assert_eq!(role_of("Trash"), Some(MailboxRole::Trash));
    assert_eq!(role_of("Starred"), Some(MailboxRole::Flagged));
    assert_eq!(role_of("All Mail"), Some(MailboxRole::Archive));
    assert_eq!(role_of("Work/Projects"), None);
    assert!(mailboxes.iter().any(|m| m.name == "Work/Projects"));
    assert!(
        !mailboxes.iter().any(|m| m.name == "UNREAD"),
        "UNREAD maps to occurrence seen flag, not a folder"
    );

    // Only the recent message inside the 14-day window was fetched; stored once despite 4 memberships.
    assert_eq!(archive.total()?, 1);
    let inbox_id = archive.role_mailbox(ACCOUNT, MailboxRole::Inbox)?;
    let work_id = mailboxes
        .iter()
        .find(|m| m.name == "Work/Projects")
        .unwrap()
        .id;
    let inbox_page = archive.page(
        &MailQuery {
            mailbox: Some(inbox_id),
            ..Default::default()
        },
        10,
    )?;
    let work_page = archive.page(
        &MailQuery {
            mailbox: Some(work_id),
            ..Default::default()
        },
        10,
    )?;
    assert_eq!(inbox_page.rows.len(), 1);
    assert_eq!(work_page.rows.len(), 1);
    assert_eq!(inbox_page.rows[0].id, work_page.rows[0].id);
    assert!(inbox_page.rows[0].unread);
    assert!(inbox_page.rows[0].starred);

    // Verify headers-first: metadata fetched via format=metadata, zero format=raw calls yet.
    let st = server.lock();
    assert!(
        st.requests
            .iter()
            .any(|r| r.query.contains("format=metadata"))
    );
    assert!(st.requests.iter().all(|r| !r.query.contains("format=raw")));
    assert!(st.requests.iter().any(|r| r.query.contains("after%3A")));
    assert_eq!(archive.gmail_rest_state(ACCOUNT)?.0.as_deref(), Some("100"));
    Ok(())
}

#[test]
fn metadata_then_on_demand_raw_fetch_preserves_exact_rfc5322_bytes() -> TestResult {
    let server = FakeGmailServer::start(ACCOUNT, "tok-1");
    let exact_raw = b"From: Sender <sender@example.test>\r\nTo: alice@gmail.com\r\nSubject: Exact Bytes\r\nDate: Sat, 19 Dec 2026 12:00:00 +0000\r\nMessage-ID: <exact-bytes@example.test>\r\nX-Custom-Header: Preserve-Me-123\r\n\r\nLine one\r\nLine two with trailing space \r\n".to_vec();
    {
        let mut st = server.lock();
        st.add_message(
            FakeMessage {
                id: "m_raw_1".into(),
                thread_id: "t_raw_1".into(),
                label_ids: vec!["INBOX".into()],
                internal_date_ms: now_ms() - 60_000,
                snippet: "Line one".into(),
                raw: exact_raw.clone(),
            },
            false,
        );
    }

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = fast_client(&server, "tok-1");

    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    let rows = archive.page(&MailQuery::default(), 10)?.rows;
    assert_eq!(rows.len(), 1);
    let msg_id = rows[0].id;
    let before = archive.detail(msg_id)?;
    assert!(before.blob.is_empty(), "headers-first leaves blob empty");
    assert_eq!(archive.gmail_rest_missing_bodies(ACCOUNT, 10)?.len(), 1);

    // Fetch raw RFC 5322 on demand using Lane::Now.
    let fetched = client
        .fetch_raw_by_id(ACCOUNT, msg_id, Lane::Now, &mut archive, &blobs, &|| false)?
        .expect("message exists");
    assert_eq!(fetched, exact_raw);

    let after = archive.detail(msg_id)?;
    assert!(!after.blob.is_empty());
    assert_eq!(blobs.get(&after.blob)?, exact_raw);
    assert!(after.text.contains("Line one"));
    assert_eq!(archive.total()?, 1, "raw hydration must not duplicate row");
    assert!(archive.gmail_rest_missing_bodies(ACCOUNT, 10)?.is_empty());
    Ok(())
}

#[test]
fn history_delta_sync_applies_additions_label_changes_and_deletions() -> TestResult {
    let server = FakeGmailServer::start(ACCOUNT, "tok-1");
    let now = now_ms();
    {
        let mut st = server.lock();
        st.add_message(
            FakeMessage {
                id: "m1".into(),
                thread_id: "t1".into(),
                label_ids: vec!["INBOX".into(), "UNREAD".into()],
                internal_date_ms: now - 10_000,
                snippet: "First".into(),
                raw: sample_mime("a@example.test", ACCOUNT, "First", "m1@test", "Body 1"),
            },
            false,
        );
    }

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = fast_client(&server, "tok-1");
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert_eq!(archive.gmail_rest_state(ACCOUNT)?.0.as_deref(), Some("100"));

    // Mutate remote server state: mark m1 read+starred, add m2.
    {
        let mut st = server.lock();
        st.update_labels("m1", &["STARRED"], &["UNREAD"], true);
        st.add_message(
            FakeMessage {
                id: "m2".into(),
                thread_id: "t2".into(),
                label_ids: vec!["INBOX".into()],
                internal_date_ms: now - 5_000,
                snippet: "Second".into(),
                raw: sample_mime("b@example.test", ACCOUNT, "Second", "m2@test", "Body 2"),
            },
            true,
        );
    }

    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    let rows = archive.page(&MailQuery::default(), 10)?.rows;
    assert_eq!(rows.len(), 2);
    let m1_row = rows.iter().find(|r| r.subject == "First").unwrap();
    assert!(!m1_row.unread);
    assert!(m1_row.starred);
    assert_eq!(archive.gmail_rest_state(ACCOUNT)?.0.as_deref(), Some("102"));

    // Delete m1 remotely and verify delta removes its live occurrences.
    server.lock().delete_message("m1", true);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    let live = archive.page(&MailQuery::default(), 10)?.rows;
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].subject, "Second");
    assert_eq!(archive.gmail_rest_state(ACCOUNT)?.0.as_deref(), Some("103"));
    Ok(())
}

#[test]
fn history_expiry_404_and_410_trigger_clean_full_resync() -> TestResult {
    for expiry_code in [404u16, 410u16] {
        let server = FakeGmailServer::start(ACCOUNT, "tok-1");
        let now = now_ms();
        {
            let mut st = server.lock();
            st.expiry_status = expiry_code;
            st.add_message(
                FakeMessage {
                    id: "m_old".into(),
                    thread_id: "t1".into(),
                    label_ids: vec!["INBOX".into()],
                    internal_date_ms: now - 20_000,
                    snippet: "Old".into(),
                    raw: sample_mime("a@example.test", ACCOUNT, "Old", "old@test", "Old"),
                },
                false,
            );
        }
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let blobs = FileBlobs::new(dir.path());
        let client = fast_client(&server, "tok-1");
        client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
        assert_eq!(archive.gmail_rest_state(ACCOUNT)?.0.as_deref(), Some("100"));

        // Expire history cursor on server and add a new message while deleting the old one.
        {
            let mut st = server.lock();
            st.history_id = 500;
            st.min_history_id = 400;
            st.delete_message("m_old", false);
            st.add_message(
                FakeMessage {
                    id: "m_fresh".into(),
                    thread_id: "t2".into(),
                    label_ids: vec!["INBOX".into()],
                    internal_date_ms: now - 5_000,
                    snippet: "Fresh".into(),
                    raw: sample_mime("b@example.test", ACCOUNT, "Fresh", "fresh@test", "Fresh"),
                },
                false,
            );
        }

        // Next sync hits 404/410 on users.history.list and automatically recovers via full resync.
        client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
        assert_eq!(archive.gmail_rest_state(ACCOUNT)?.0.as_deref(), Some("500"));
        let rows = archive.page(&MailQuery::default(), 10)?.rows;
        assert_eq!(
            rows.len(),
            1,
            "expired cursor ({expiry_code}) should resync"
        );
        assert_eq!(rows[0].subject, "Fresh");
    }
    Ok(())
}

#[test]
fn retry_after_429_and_503_backoff_and_succeed() -> TestResult {
    let server = FakeGmailServer::start(ACCOUNT, "tok-1");
    {
        let mut st = server.lock();
        // Inject HTTP 429 with Retry-After: 0, then HTTP 503 with Retry-After: 0.
        st.injected_responses.push_back((429, Some("0".into())));
        st.injected_responses.push_back((503, Some("0".into())));
    }
    let client = fast_client(&server, "tok-1");
    let profile = client.profile()?;
    assert_eq!(profile.email_address, ACCOUNT);
    // 2 throttled attempts + 1 successful attempt = 3 profile requests.
    let profile_calls = server
        .lock()
        .requests
        .iter()
        .filter(|r| r.path.ends_with("/profile"))
        .count();
    assert_eq!(profile_calls, 3);
    Ok(())
}

#[test]
fn unauthorized_401_triggers_single_flight_refresh_and_retries_once() -> TestResult {
    struct RotatingProvider {
        refreshes: AtomicUsize,
        server_state: Arc<std::sync::Mutex<fake_gmail::FakeState>>,
        keep_failing: bool,
    }
    impl TokenProvider for RotatingProvider {
        fn current_token(&self) -> moonmail_network::gmail_rest::Result<SecretString> {
            Ok(SecretString::from("stale-token"))
        }
        fn refresh_token(
            &self,
            _failed: &SecretString,
        ) -> moonmail_network::gmail_rest::Result<SecretString> {
            self.refreshes.fetch_add(1, Ordering::AcqRel);
            if self.keep_failing {
                Ok(SecretString::from("still-wrong-token"))
            } else {
                self.server_state.lock().unwrap().valid_token = "fresh-token".into();
                Ok(SecretString::from("fresh-token"))
            }
        }
    }

    let server = FakeGmailServer::start(ACCOUNT, "server-expects-newer");
    let provider = Arc::new(RotatingProvider {
        refreshes: AtomicUsize::new(0),
        server_state: Arc::clone(&server.state),
        keep_failing: false,
    });
    let client = Client::with_components(
        &server.base_url(),
        Arc::new(SingleFlightToken::new(provider.clone())),
        Arc::new(QuotaLimiter::with_rate(6_000.0, 6_000.0)),
    )?;
    let profile = client.profile()?;
    assert_eq!(profile.email_address, ACCOUNT);
    assert_eq!(provider.refreshes.load(Ordering::Acquire), 1);

    // Persistent 401 must retry at most once and return Unauthorized.
    let bad_provider = Arc::new(RotatingProvider {
        refreshes: AtomicUsize::new(0),
        server_state: Arc::clone(&server.state),
        keep_failing: true,
    });
    let failing = Client::with_components(
        &server.base_url(),
        Arc::new(SingleFlightToken::new(bad_provider.clone())),
        Arc::new(QuotaLimiter::with_rate(6_000.0, 6_000.0)),
    )?;
    assert!(matches!(failing.profile(), Err(GmailError::Unauthorized)));
    assert_eq!(bad_provider.refreshes.load(Ordering::Acquire), 1);
    Ok(())
}

#[test]
fn writes_drafts_and_thread_id_send_require_write_access_and_preserve_thread() -> TestResult {
    let Ok(access) = write_access() else {
        // Under `--features read-only`, WriteAccess is uninhabited so writes cannot run.
        return Ok(());
    };
    let server = FakeGmailServer::start(ACCOUNT, "tok-1");
    {
        let mut st = server.lock();
        st.add_message(
            FakeMessage {
                id: "orig_1".into(),
                thread_id: "thread_xyz_42".into(),
                label_ids: vec!["INBOX".into(), "UNREAD".into()],
                internal_date_ms: now_ms() - 10_000,
                snippet: "Hello".into(),
                raw: sample_mime(
                    "bob@example.test",
                    ACCOUNT,
                    "Topic",
                    "orig@example.test",
                    "Hi",
                ),
            },
            false,
        );
    }

    let client = fast_client(&server, "tok-1").with_write_access(write_access()?);

    // Label create -> rename -> modify message -> trash -> untrash -> delete label.
    let created = client.create_label(&access, "Projects", Lane::Now)?;
    let renamed = client.rename_label(&access, &created.id, "Projects/2026", Lane::Now)?;
    assert_eq!(renamed.name, "Projects/2026");

    let modified = client.modify_message(
        &access,
        "orig_1",
        &[created.id.as_str(), "STARRED"],
        &["UNREAD"],
        Lane::Now,
    )?;
    assert!(modified.label_ids.iter().any(|l| l == &created.id));
    assert!(modified.label_ids.iter().any(|l| l == "STARRED"));
    assert!(!modified.label_ids.iter().any(|l| l == "UNREAD"));

    let trashed = client.trash_message(&access, "orig_1", Lane::Now)?;
    assert!(trashed.label_ids.iter().any(|l| l == "TRASH"));
    let untrashed = client.untrash_message(&access, "orig_1", Lane::Now)?;
    assert!(!untrashed.label_ids.iter().any(|l| l == "TRASH"));
    client.delete_label(&access, &created.id, Lane::Now)?;

    // Draft lifecycle: create -> update -> get -> send -> create & delete.
    let draft_raw = sample_mime(ACCOUNT, "bob@example.test", "Draft 1", "d1@test", "v1");
    let draft = client.create_draft(&access, &draft_raw, Some("thread_xyz_42"), Lane::Now)?;
    let draft_v2 = sample_mime(ACCOUNT, "bob@example.test", "Draft 1", "d1@test", "v2");
    client.update_draft(
        &access,
        &draft.id,
        &draft_v2,
        Some("thread_xyz_42"),
        Lane::Now,
    )?;
    let (_, fetched_draft) = client.get_draft(&draft.id, Lane::Now, &|| false)?;
    assert_eq!(fetched_draft, draft_v2);
    let sent_draft = client.send_draft(&access, &draft.id, Lane::Now)?;
    assert_eq!(sent_draft.thread_id, "thread_xyz_42");
    let disposable = client.create_draft(&access, &draft_raw, None, Lane::Now)?;
    client.delete_draft(&access, &disposable.id, Lane::Now)?;

    // Submission preserving threadId + Bcc without mutating frozen MIME + SentCopy::Server.
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let reply_raw = format!(
        "From: {ACCOUNT}\r\nTo: bob@example.test\r\nSubject: Re: Topic\r\nIn-Reply-To: <orig@example.test>\r\nReferences: <orig@example.test>\r\nMessage-ID: <reply-1@example.test>\r\n\r\nReply text\r\n"
    )
    .into_bytes();
    let resolved_thread =
        archive.gmail_rest_thread_for_reply(ACCOUNT, Some("orig@example.test"), &[])?;
    assert_eq!(resolved_thread.as_deref(), Some("thread_xyz_42"));

    let mut submission = GmailSubmission::new(&client, resolved_thread);
    submission.submit(
        &access,
        ACCOUNT,
        &["bob@example.test".into(), "bcc@example.test".into()],
        &reply_raw,
    )?;
    let sent = server.lock().sent.last().unwrap().clone();
    assert_eq!(sent.thread_id.as_deref(), Some("thread_xyz_42"));
    let sent_text = String::from_utf8_lossy(&sent.raw);
    assert!(sent_text.contains("Bcc: bcc@example.test"));
    Ok(())
}

#[test]
fn interrupted_sync_retains_durable_work_and_resumes_cleanly() -> TestResult {
    let server = FakeGmailServer::start(ACCOUNT, "tok-1");
    let now = now_ms();
    {
        let mut st = server.lock();
        st.page_size = 2;
        for i in 1..=5 {
            st.add_message(
                FakeMessage {
                    id: format!("m_{i}"),
                    thread_id: format!("t_{i}"),
                    label_ids: vec!["INBOX".into()],
                    internal_date_ms: now - (i * 10_000),
                    snippet: format!("Snippet {i}"),
                    raw: sample_mime(
                        "a@example.test",
                        ACCOUNT,
                        &format!("Subject {i}"),
                        &format!("msg-{i}@example.test"),
                        &format!("Body {i}"),
                    ),
                },
                false,
            );
        }
    }

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = fast_client(&server, "tok-1");

    // Cancel partway through metadata fetching (after 2 metadata requests).
    let server_ref = Arc::clone(&server.state);
    let interrupted = client.sync(
        ACCOUNT,
        &mut archive,
        &blobs,
        |_| {},
        move || {
            server_ref
                .lock()
                .unwrap()
                .requests
                .iter()
                .filter(|r| r.query.contains("format=metadata"))
                .count()
                >= 2
        },
    );
    assert!(matches!(interrupted, Err(Error::Cancelled)));
    // History cursor MUST NOT advance on an interrupted initial sync!
    assert_eq!(archive.gmail_rest_state(ACCOUNT)?.0, None);

    // Resume to completion; all 5 messages arrive and historyId checkpoints cleanly.
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert_eq!(archive.total()?, 5);
    assert_eq!(archive.gmail_rest_state(ACCOUNT)?.0.as_deref(), Some("100"));
    Ok(())
}

#[test]
fn read_only_account_write_tripwire_sends_zero_mutations_and_records_dry_run() -> TestResult {
    let server = FakeGmailServer::start(ACCOUNT, "tok-1");
    {
        let mut st = server.lock();
        st.add_message(
            FakeMessage {
                id: "ro_1".into(),
                thread_id: "t_ro".into(),
                label_ids: vec!["INBOX".into(), "UNREAD".into()],
                internal_date_ms: now_ms() - 5_000,
                snippet: "Read-only test".into(),
                raw: sample_mime("a@example.test", ACCOUNT, "RO", "ro@test", "Body"),
            },
            false,
        );
    }

    let account = gmail_account(true);
    assert!(account.write_access().is_err());

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    // Client without WriteAccess (read-only).
    let client = fast_client(&server, "tok-1");
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    // Queue local flag and folder edits while read-only.
    let rows = archive.page(&MailQuery::default(), 10)?.rows;
    assert_eq!(rows.len(), 1);
    archive.set_flag(rows[0].id, "seen", true)?;
    archive.queue_folder_edit(
        ACCOUNT,
        moonmail_store::FolderEdit::Create("ShouldNotSend".into()),
    )?;

    // Sync again as read-only: queued changes must be held back & logged in dry_run.
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;
    assert!(
        server.lock().mutations.is_empty(),
        "read-only tripwire tripped! mutations: {:?}",
        server.lock().mutations
    );
    assert!(
        !archive.dry_runs(10)?.is_empty(),
        "read-only sync must record held-back changes in dry_run"
    );
    Ok(())
}

#[test]
fn queued_flag_move_and_folder_edits_flush_through_write_access() -> TestResult {
    let Ok(access) = write_access() else {
        return Ok(());
    };
    let server = FakeGmailServer::start(ACCOUNT, "tok-1");
    {
        let mut st = server.lock();
        st.add_user_label("Label_work", "Work");
        st.add_message(
            FakeMessage {
                id: "q_1".into(),
                thread_id: "t_q".into(),
                label_ids: vec!["INBOX".into(), "UNREAD".into()],
                internal_date_ms: now_ms() - 5_000,
                snippet: "Queue flush".into(),
                raw: sample_mime("a@example.test", ACCOUNT, "Queue Test", "q1@test", "Body"),
            },
            false,
        );
    }

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let client = fast_client(&server, "tok-1").with_write_access(access);
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let mailboxes = archive.mailboxes()?;
    let inbox_id = archive.role_mailbox(ACCOUNT, MailboxRole::Inbox)?;
    let trash_id = archive.role_mailbox(ACCOUNT, MailboxRole::Trash)?;
    let rows = archive
        .page(
            &MailQuery {
                mailbox: Some(inbox_id),
                ..Default::default()
            },
            10,
        )?
        .rows;
    assert_eq!(rows.len(), 1);
    let msg_id = rows[0].id;
    assert!(mailboxes.iter().any(|m| m.name == "Work"));

    // Queue read + star + move to Trash, flush on sync, then queue label create "Finance".
    archive.set_flag(msg_id, "seen", true)?;
    archive.set_flag(msg_id, "flagged", true)?;
    archive.queue_moves(
        &[msg_id],
        Some(inbox_id),
        moonmail_store::MoveTarget::Folder(trash_id),
    )?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    archive.queue_folder_edit(
        ACCOUNT,
        moonmail_store::FolderEdit::Create("Finance".into()),
    )?;
    client.sync(ACCOUNT, &mut archive, &blobs, |_| {}, || false)?;

    let st = server.lock();
    let msg = st.messages.get("q_1").unwrap();
    assert!(!msg.label_ids.iter().any(|l| l == "UNREAD"));
    assert!(msg.label_ids.iter().any(|l| l == "STARRED"));
    assert!(msg.label_ids.iter().any(|l| l == "TRASH"));
    assert!(st.labels.iter().any(|l| l.name == "Finance"));
    Ok(())
}

#[test]
fn live_gmail_rest_worker_syncs_and_transitions_to_manual() -> TestResult {
    let server = FakeGmailServer::start(ACCOUNT, "tok-live");
    {
        let mut st = server.lock();
        st.add_message(
            FakeMessage {
                id: "live_1".into(),
                thread_id: "t_live".into(),
                label_ids: vec!["INBOX".into()],
                internal_date_ms: now_ms() - 5_000,
                snippet: "Live".into(),
                raw: sample_mime("a@example.test", ACCOUNT, "Live Sync", "live@test", "Hi"),
            },
            false,
        );
    }

    let dir = tempfile::tempdir()?;
    Archive::open(dir.path())?;
    let base = server.base_url();
    let live = moonmail_network::LiveAccount::start_gmail_rest_with(
        dir.path().to_owned(),
        ACCOUNT.to_owned(),
        0,
        move || {
            Ok(Client::with_components(
                &base,
                Arc::new(SingleFlightToken::from_static(SecretString::from(
                    "tok-live",
                ))),
                Arc::new(QuotaLimiter::with_rate(6_000.0, 6_000.0)),
            )?)
        },
    )?;
    live.sync();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut synced = false;
    while std::time::Instant::now() < deadline {
        for event in live.events() {
            if matches!(event, moonmail_network::LiveStatus::Manual)
                && Archive::open(dir.path())?.total()? == 1
            {
                synced = true;
                break;
            }
        }
        if synced {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(synced, "LiveAccount Gmail REST worker should complete sync");
    Ok(())
}
