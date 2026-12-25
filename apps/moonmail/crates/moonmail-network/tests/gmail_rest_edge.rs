//! Edge-case conformance tests for Gmail REST v1 covering:
//! - Switching an already-synced Google IMAP account to Gmail REST (migrating `gm_msgid`)
//! - Archiving via Moonmail's `\\Inbox` keyword removal
//! - Refreshing newly created remote labels encountered mid-delta before cursor advance
//! - Claiming permanent deletions one-by-one so cancelled/failed passes leave untouched ops `queued`
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/fake_gmail.rs"]
mod fake_gmail;

use {
    fake_gmail::{FakeGmailServer, FakeMessage},
    moonmail_core::{MailQuery, MailRepository, MailboxRole},
    moonmail_network::{
        Account, SecretString,
        gmail_rest::{Client, QuotaLimiter, SingleFlightToken},
    },
    moonmail_store::{Archive, DeletionTarget, FileBlobs, IncomingMessage},
    std::sync::Arc,
};

const EMAIL: &str = "alice@gmail.com";

fn rfc5322(from: &str, to: &str, subject: &str, msg_id: &str, body: &str) -> Vec<u8> {
    format!(
        "From: {from}\r\n\
         To: {to}\r\n\
         Subject: {subject}\r\n\
         Date: Thu, 14 May 2026 10:00:00 +0000\r\n\
         Message-ID: <{msg_id}>\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         \r\n\
         {body}\r\n"
    )
    .into_bytes()
}

fn now_ms() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp() * 1000
}

fn make_client(server: &FakeGmailServer, token: &str, writable: bool) -> Client {
    let client = Client::with_components(
        &server.base_url(),
        Arc::new(SingleFlightToken::from_static(SecretString::from(
            token.to_owned(),
        ))),
        Arc::new(QuotaLimiter::with_rate(6_000.0, 6_000.0)),
    )
    .expect("client");
    if writable {
        let mut account = Account::gmail_rest(EMAIL).expect("account");
        account.read_only = false;
        if let Ok(access) = account.write_access() {
            return client.with_write_access(access);
        }
    }
    client
}

#[test]
fn switching_from_imap_to_gmail_rest_migrates_existing_gm_msgid_row() {
    let hex_id = "18f0a1b2c3d4e5f6";
    let gm_msgid = u64::from_str_radix(hex_id, 16).expect("hex").to_be_bytes();
    let raw = rfc5322(
        "bob@example.com",
        EMAIL,
        "Migrated From IMAP",
        "imap-migrated@example.com",
        "Already downloaded under IMAP",
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let mut archive = Archive::open(dir.path()).expect("archive");
    let blobs = FileBlobs::new(dir.path());
    let imap_inbox = archive.mailbox(EMAIL, "INBOX").expect("imap inbox");
    let original_id = archive
        .ingest(
            &moonmail_mime::StalwartParser::default(),
            &blobs,
            IncomingMessage {
                account: EMAIL,
                mailbox: imap_inbox,
                origin: "imap:INBOX:1:42",
                epoch: 1,
                uid: Some(42),
                seen: true,
                starred: false,
                received_at: now_ms() / 1000,
                raw: &raw,
            },
        )
        .expect("ingest imap");
    // Stamp `gm_msgid` on the IMAP row just as Gmail IMAP X-GM-MSGID sync does.
    let db = rusqlite::Connection::open(dir.path().join("archive.sqlite3")).expect("sqlite");
    db.execute(
        "UPDATE messages SET gm_msgid=?2 WHERE id=?1",
        rusqlite::params![original_id.0 as i64, gm_msgid.as_slice()],
    )
    .expect("set gm_msgid");
    drop(db);

    let server = FakeGmailServer::start(EMAIL, "tok");
    server.with_state(|st| {
        st.add_message(
            FakeMessage {
                id: hex_id.into(),
                thread_id: "18f0a1b2c3d40000".into(),
                label_ids: vec!["INBOX".into(), "STARRED".into()],
                internal_date_ms: now_ms(),
                snippet: "Already downloaded under IMAP".into(),
                raw: raw.clone(),
            },
            false,
        );
    });

    let client = make_client(&server, "tok", false);
    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("Gmail REST sync must migrate existing IMAP gm_msgid row cleanly");

    let detail = archive.detail(original_id).expect("existing row preserved");
    assert!(
        !detail.blob.is_empty(),
        "migrated row must preserve already-downloaded IMAP blob"
    );
    assert!(
        detail.summary.starred,
        "migrated row must reflect REST flags"
    );
    let (remote, fetched) = archive
        .gmail_rest_remote_for_message(EMAIL, original_id)
        .expect("remote lookup")
        .expect("row linked to Gmail REST handle");
    assert_eq!(remote, hex_id);
    assert!(fetched, "existing blob should mark body_fetched = true");
}

#[test]
fn archive_action_translates_inbox_keyword_and_removes_inbox_label() {
    if moonmail_network::READ_ONLY_BUILD {
        return;
    }
    let server = FakeGmailServer::start(EMAIL, "tok");
    let raw = rfc5322(
        "bob@example.com",
        EMAIL,
        "Archive Me",
        "archive-me@example.com",
        "Body",
    );
    server.with_state(|st| {
        st.add_message(
            FakeMessage {
                id: "18f0000000000001".into(),
                thread_id: "18f0000000000002".into(),
                label_ids: vec!["INBOX".into()],
                internal_date_ms: now_ms(),
                snippet: "Body".into(),
                raw,
            },
            false,
        );
    });

    let dir = tempfile::tempdir().expect("tempdir");
    let mut archive = Archive::open(dir.path()).expect("archive");
    let blobs = FileBlobs::new(dir.path());
    let client = make_client(&server, "tok", true);
    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("initial sync");

    let inbox_id = archive
        .role_mailbox(EMAIL, MailboxRole::Inbox)
        .expect("inbox");
    let rows = archive
        .page(
            &MailQuery {
                mailbox: Some(inbox_id),
                ..MailQuery::default()
            },
            10,
        )
        .expect("rows");
    assert_eq!(rows.rows.len(), 1);
    let msg_id = rows.rows[0].id;

    // Queue the exact Gmail system label removal that Moonmail's Archive action queues.
    archive
        .set_gmail_labels(&[msg_id], "\\Inbox", false)
        .expect("queue \\Inbox removal");

    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("flush archive");

    server.with_state(|st| {
        let msg = &st.messages["18f0000000000001"];
        assert!(
            !msg.label_ids.iter().any(|l| l == "INBOX"),
            "Archive must remove INBOX label on Gmail, got {:?}",
            msg.label_ids
        );
    });
    let inbox_after = archive
        .page(
            &MailQuery {
                mailbox: Some(inbox_id),
                ..MailQuery::default()
            },
            10,
        )
        .expect("inbox after");
    assert!(
        inbox_after.rows.is_empty(),
        "archived message must leave local INBOX"
    );
    let archive_id = archive
        .role_mailbox(EMAIL, MailboxRole::Archive)
        .expect("archive");
    let archive_rows = archive
        .page(
            &MailQuery {
                mailbox: Some(archive_id),
                ..MailQuery::default()
            },
            10,
        )
        .expect("archive rows");
    assert_eq!(
        archive_rows.rows.len(),
        1,
        "archived message must remain in All Mail"
    );
}

#[test]
fn failed_deletion_metadata_check_leaves_untouched_operations_queued() {
    if moonmail_network::READ_ONLY_BUILD {
        return;
    }
    let server = FakeGmailServer::start(EMAIL, "tok");
    let ts = now_ms();
    server.with_state(|st| {
        for i in 1..=2 {
            st.add_message(
                FakeMessage {
                    id: format!("trash_{i}"),
                    thread_id: format!("t_{i}"),
                    label_ids: vec!["TRASH".into()],
                    internal_date_ms: ts - i * 1000,
                    snippet: "Trash".into(),
                    raw: rfc5322(
                        "a@example.com",
                        EMAIL,
                        &format!("Trash {i}"),
                        &format!("trash{i}@example.com"),
                        "Body",
                    ),
                },
                false,
            );
        }
    });

    let dir = tempfile::tempdir().expect("tempdir");
    let mut archive = Archive::open(dir.path()).expect("archive");
    let blobs = FileBlobs::new(dir.path());
    let client = make_client(&server, "tok", true);
    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("initial sync");

    let trash_id = archive
        .role_mailbox(EMAIL, MailboxRole::Trash)
        .expect("trash");
    let (rev, _) = archive.deletion_bounds(trash_id, 0, None).expect("bounds");
    archive
        .queue_expunge(
            EMAIL,
            trash_id,
            "Trash",
            0,
            MailboxRole::Trash,
            DeletionTarget::Through(rev),
        )
        .expect("queue expunge");

    // Cancel right after labels.list before deletions flush.
    let labels_seen_before = server.with_state(|st| {
        st.requests
            .iter()
            .filter(|r| r.path.ends_with("/labels"))
            .count()
    });
    let err = client
        .sync(
            EMAIL,
            &mut archive,
            &blobs,
            |_| {},
            || {
                server.with_state(|st| {
                    st.requests
                        .iter()
                        .filter(|r| r.path.ends_with("/labels"))
                        .count()
                        > labels_seen_before
                })
            },
        )
        .expect_err("sync should cancel right before deletions");
    let _ = err;

    // Both deletions MUST still be `queued`, never stranded in `unknown`.
    let ops = archive.remote_operations(None).expect("ops");
    assert_eq!(ops.len(), 2);
    assert!(
        ops.iter().all(|op| op.state.as_str() == "queued"),
        "untouched deletions must stay queued when interrupted"
    );

    // Next uninterrupted sync deletes both cleanly.
    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("second sync deletes both");
    let ops_after = archive.remote_operations(None).expect("ops after");
    assert!(
        ops_after.iter().all(|op| op.state.as_str() == "done"),
        "both queued deletions should complete on retry"
    );
    server.with_state(|st| {
        assert!(st.messages.is_empty());
    });
}

#[test]
fn unknown_label_created_mid_delta_refreshes_labels_before_cursor_advance() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let server = FakeGmailServer::start(EMAIL, "tok");
    server.with_state(|st| {
        st.add_message(
            FakeMessage {
                id: "m1".into(),
                thread_id: "t1".into(),
                label_ids: vec!["INBOX".into()],
                internal_date_ms: now_ms(),
                snippet: "Hello".into(),
                raw: rfc5322(
                    "bob@example.com",
                    EMAIL,
                    "Late Label",
                    "late@example.com",
                    "Hi",
                ),
            },
            false,
        );
    });

    let dir = tempfile::tempdir().expect("tempdir");
    let mut archive = Archive::open(dir.path()).expect("archive");
    let blobs = FileBlobs::new(dir.path());
    let client = make_client(&server, "tok", false);
    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("initial sync");

    // Simulate a new Gmail label being created and applied to `m1` AFTER sync #2's
    // initial `refresh_labels` call and BEFORE `delta` reads history/metadata.
    let labels_before = server.with_state(|st| {
        st.requests
            .iter()
            .filter(|r| r.path.ends_with("/labels"))
            .count()
    });
    let injected = AtomicBool::new(false);
    client
        .sync(
            EMAIL,
            &mut archive,
            &blobs,
            |_| {},
            || {
                if !injected.load(Ordering::Acquire) {
                    server.with_state(|st| {
                        let seen = st
                            .requests
                            .iter()
                            .filter(|r| r.path.ends_with("/labels"))
                            .count();
                        if seen > labels_before {
                            st.add_user_label("Label_Late", "LateFolder");
                            st.update_labels("m1", &["Label_Late"], &[], true);
                            injected.store(true, Ordering::Release);
                        }
                    });
                }
                false
            },
        )
        .expect("delta sync with late label");

    assert!(injected.load(Ordering::Acquire));
    let late_mailbox = archive
        .gmail_rest_label_map(EMAIL)
        .expect("label map")
        .into_iter()
        .find(|(remote, ..)| remote == "Label_Late")
        .map(|(_, id, _)| id)
        .expect("LateFolder must be refreshed into gmail_rest_labels");
    let late_rows = archive
        .page(
            &MailQuery {
                mailbox: Some(late_mailbox),
                ..MailQuery::default()
            },
            10,
        )
        .expect("late rows");
    assert_eq!(
        late_rows.rows.len(),
        1,
        "m1 must appear in newly created LateFolder before cursor advances"
    );
}
