//! Additional offline conformance tests for Gmail REST v1 covering:
//! - Permanent deletion safety when a Trash/Spam message was restored remotely
//! - Interrupted initial sync recovery without skipping intervening remote edits
//! - Queued label Rename / Delete edits (epoch=0) and local-edit rejection
//! - Bidirectional draft sync (upload/update/delete + remote import + read-only)
//! - Expanding sync windows with an existing `historyId` cursor
//! - Shared per-account quota backoff across clients
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/fake_gmail.rs"]
mod fake_gmail;

use {
    fake_gmail::{FakeDraft, FakeGmailServer, FakeMessage},
    moonmail_core::{MailQuery, MailRepository, MailboxRole},
    moonmail_network::{
        Account, Error, LoginSecret, SecretString,
        gmail_rest::{Client, QuotaLimiter, SingleFlightToken, SyncConfig},
    },
    moonmail_store::{Archive, DeletionTarget, Draft, FileBlobs, FolderEdit},
    std::{
        sync::{Arc, atomic::Ordering},
        time::Duration,
    },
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
fn restored_trash_message_is_marked_stale_and_not_deleted() {
    if moonmail_network::READ_ONLY_BUILD {
        return;
    }
    let server = FakeGmailServer::start(EMAIL, "tok");
    let ts = now_ms();
    server.with_state(|st| {
        st.add_message(
            FakeMessage {
                id: "m_restored".into(),
                thread_id: "t_restored".into(),
                label_ids: vec!["TRASH".into()],
                internal_date_ms: ts,
                snippet: "Restored remotely".into(),
                raw: rfc5322(
                    "bob@example.com",
                    EMAIL,
                    "Restored",
                    "restored@example.com",
                    "Keep me",
                ),
            },
            false,
        );
        st.add_message(
            FakeMessage {
                id: "m_goner".into(),
                thread_id: "t_goner".into(),
                label_ids: vec!["TRASH".into()],
                internal_date_ms: ts - 1000,
                snippet: "Still in trash".into(),
                raw: rfc5322(
                    "bob@example.com",
                    EMAIL,
                    "Still Trash",
                    "goner@example.com",
                    "Delete me",
                ),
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

    let trash_id = archive
        .role_mailbox(EMAIL, MailboxRole::Trash)
        .expect("trash mailbox");
    let trash_rows = archive
        .page(
            &MailQuery {
                mailbox: Some(trash_id),
                ..MailQuery::default()
            },
            50,
        )
        .expect("trash rows");
    assert_eq!(trash_rows.rows.len(), 2);

    // Queue permanent deletion for both Trash messages locally.
    let (revision, _) = archive.deletion_bounds(trash_id, 0, None).expect("bounds");
    let queued = archive
        .queue_expunge(
            EMAIL,
            trash_id,
            "Trash",
            0,
            MailboxRole::Trash,
            DeletionTarget::Through(revision),
        )
        .expect("queue expunge");
    assert_eq!(queued, 2);

    // Before sync runs, another device restores `m_restored` out of TRASH into INBOX.
    server.with_state(|st| {
        st.update_labels("m_restored", &["INBOX"], &["TRASH"], true);
    });

    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("flush deletions");

    // `m_restored` must NOT be deleted on Gmail; `m_goner` MUST be deleted.
    server.with_state(|st| {
        assert!(
            st.messages.contains_key("m_restored"),
            "restored message must survive permanent deletion flush"
        );
        assert!(
            !st.messages.contains_key("m_goner"),
            "still-trashed message must be permanently deleted"
        );
    });

    let ops = archive.remote_operations(None).expect("expunge ops");
    assert!(
        ops.iter().any(|op| op.state.as_str() == "stale"),
        "restored message op should be marked stale"
    );
    assert!(
        ops.iter().any(|op| op.state.as_str() == "done"),
        "still-trashed message op should be marked done"
    );
}

#[test]
fn interrupted_initial_sync_does_not_skip_remote_changes() {
    let server = FakeGmailServer::start(EMAIL, "tok");
    let ts = now_ms();
    server.with_state(|st| {
        st.page_size = 2;
        for i in 0..4 {
            st.add_message(
                FakeMessage {
                    id: format!("m{i}"),
                    thread_id: format!("t{i}"),
                    label_ids: vec!["INBOX".into(), "UNREAD".into()],
                    internal_date_ms: ts - i * 1000,
                    snippet: format!("Msg {i}"),
                    raw: rfc5322(
                        "a@example.com",
                        EMAIL,
                        &format!("Subject {i}"),
                        &format!("mid{i}@example.com"),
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
    let client = make_client(&server, "tok", false);

    // Interrupt attempt #1 after 35 messages/chunks so some messages are already stored
    // in SQLite (with chunk size 32, seed 40 messages and stop after first chunk commits!).
    server.with_state(|st| {
        st.page_size = 50;
        for i in 4..40 {
            st.add_message(
                FakeMessage {
                    id: format!("m{i}"),
                    thread_id: format!("t{i}"),
                    label_ids: vec!["INBOX".into(), "UNREAD".into()],
                    internal_date_ms: ts - i * 1000,
                    snippet: format!("Msg {i}"),
                    raw: rfc5322(
                        "a@example.com",
                        EMAIL,
                        &format!("Subject {i}"),
                        &format!("mid{i}@example.com"),
                        "Body",
                    ),
                },
                false,
            );
        }
    });
    let err = client
        .sync(
            EMAIL,
            &mut archive,
            &blobs,
            |_| {},
            // First 32-message chunk commits m0..m31, then cancels during second chunk.
            || {
                server.with_state(|st| {
                    st.requests
                        .iter()
                        .filter(|r| r.method == "GET" && r.path.contains("/messages/"))
                        .count()
                        >= 34
                })
            },
        )
        .expect_err("first attempt should cancel");
    assert!(
        matches!(
            err,
            Error::Cancelled
                | Error::GmailRest(moonmail_network::gmail_rest::GmailError::Cancelled)
        ),
        "unexpected error: {err:?}"
    );
    assert!(
        archive.gmail_rest_state(EMAIL).expect("state").0.is_none(),
        "historyId must not commit until initial sync completes"
    );
    assert!(
        archive
            .gmail_rest_pending_history(EMAIL)
            .expect("pending")
            .is_some(),
        "pending baseline historyId should be persisted across interruption"
    );
    let inbox_id = archive
        .role_mailbox(EMAIL, MailboxRole::Inbox)
        .expect("inbox");
    let partial = archive
        .page(
            &MailQuery {
                mailbox: Some(inbox_id),
                ..MailQuery::default()
            },
            50,
        )
        .expect("partial rows");
    assert!(
        partial.rows.iter().any(|r| r.subject == "Subject 0"),
        "m0 must already be persisted before pause so resume exercises skipped-existing path (stored={})",
        partial.rows.len()
    );

    // Mutate m0 remotely while sync is paused: mark read + star!
    server.with_state(|st| {
        st.update_labels("m0", &["STARRED"], &["UNREAD"], true);
    });

    // Resume sync; it must apply m0's remote change via baseline delta replay.
    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("resumed sync");

    assert!(
        archive
            .gmail_rest_pending_history(EMAIL)
            .expect("pending cleared")
            .is_none()
    );
    let rows = archive
        .page(
            &MailQuery {
                mailbox: Some(inbox_id),
                ..MailQuery::default()
            },
            50,
        )
        .expect("rows");
    assert_eq!(rows.rows.len(), 40);
    let m0 = rows
        .rows
        .iter()
        .find(|r| r.subject == "Subject 0")
        .expect("m0 present");
    assert!(!m0.unread, "m0 read change during interruption must apply");
    assert!(m0.starred, "m0 star change during interruption must apply");
}

#[test]
fn queued_label_rename_and_delete_work_for_gmail_rest_and_local_edits_rejected() {
    if moonmail_network::READ_ONLY_BUILD {
        return;
    }
    let server = FakeGmailServer::start(EMAIL, "tok");
    server.with_state(|st| {
        st.add_user_label("Label_Work", "Work");
        st.add_user_label("Label_Work_Sub", "Work/Urgent");
        st.add_user_label("Label_Old", "Obsolete");
    });

    let dir = tempfile::tempdir().expect("tempdir");
    let mut archive = Archive::open(dir.path()).expect("archive");
    let blobs = FileBlobs::new(dir.path());
    let client = make_client(&server, "tok", true);
    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("initial sync");

    // Local-only edits must be rejected on Gmail REST accounts.
    let local_err = archive.edit_local_folder(EMAIL, FolderEdit::Create("Nope".into()));
    assert!(
        local_err.is_err(),
        "edit_local_folder must reject Gmail REST accounts"
    );

    // 1. Queue Rename on synced epoch=0 Gmail label (with nested child label).
    let work_id = archive
        .gmail_rest_label_map(EMAIL)
        .expect("labels")
        .into_iter()
        .find(|(remote, ..)| remote == "Label_Work")
        .map(|(_, id, _)| id)
        .expect("work mailbox");
    archive
        .queue_folder_edit(
            EMAIL,
            FolderEdit::Rename {
                id: work_id,
                name: "Projects".into(),
            },
        )
        .expect("queue rename must succeed for synced Gmail REST label");
    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("flush rename");

    server.with_state(|st| {
        assert!(
            st.labels
                .iter()
                .any(|l| l.id == "Label_Work" && l.name == "Projects")
        );
        assert!(
            st.labels
                .iter()
                .any(|l| l.id == "Label_Work_Sub" && l.name == "Projects/Urgent")
        );
    });

    // 2. Queue Delete on synced epoch=0 Gmail label.
    let old_id = archive
        .gmail_rest_label_map(EMAIL)
        .expect("labels")
        .into_iter()
        .find(|(remote, ..)| remote == "Label_Old")
        .map(|(_, id, _)| id)
        .expect("old mailbox");
    archive
        .queue_folder_edit(EMAIL, FolderEdit::Delete(old_id))
        .expect("queue delete must succeed for synced Gmail REST label");
    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("flush delete");

    server.with_state(|st| {
        assert!(!st.labels.iter().any(|l| l.id == "Label_Old"));
    });
}

#[test]
fn draft_sync_uploads_updates_deletes_and_imports_respecting_read_only() {
    let server = FakeGmailServer::start(EMAIL, "tok");
    server.with_state(|st| {
        st.drafts.insert(
            "remote_d1".into(),
            FakeDraft {
                id: "remote_d1".into(),
                message_id: "remote_dm1".into(),
                thread_id: "thread_remote".into(),
                raw: rfc5322(
                    EMAIL,
                    "friend@example.com",
                    "From Webmail",
                    "webdraft@example.com",
                    "Draft written on Gmail web",
                ),
            },
        );
    });

    let dir = tempfile::tempdir().expect("tempdir");
    let mut archive = Archive::open(dir.path()).expect("archive");
    let blobs = FileBlobs::new(dir.path());

    // Create a local dirty draft before syncing with a READ-ONLY client.
    let mut local_draft = Draft {
        id: "local-draft-1".into(),
        account: EMAIL.into(),
        recipients: "colleague@example.com".into(),
        subject: "Local Draft V1".into(),
        body: "First version".into(),
        ..Draft::default()
    };
    archive.save_draft(&local_draft).expect("save draft");

    // 1. Read-only sync imports the remote Gmail draft and sends ZERO mutations.
    let ro_client = make_client(&server, "tok", false);
    ro_client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("read-only sync");
    server.with_state(|st| {
        assert!(
            st.mutations.is_empty(),
            "read-only sync must not mutate server drafts"
        );
    });
    let drafts_after_ro = archive.drafts(None, 50).expect("drafts");
    assert_eq!(drafts_after_ro.rows.len(), 2);
    assert!(
        drafts_after_ro
            .rows
            .iter()
            .any(|d| d.subject == "From Webmail"),
        "remote Gmail draft should be imported on read-only sync"
    );

    if moonmail_network::READ_ONLY_BUILD {
        return;
    }

    // 2. Writable sync uploads the local dirty draft via `users.drafts.create`.
    let rw_client = make_client(&server, "tok", true);
    rw_client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("writable sync 1");
    let remote_id = archive
        .gmail_rest_draft_binding(EMAIL, "local-draft-1")
        .expect("binding")
        .expect("local draft should be bound to remote draft");
    server.with_state(|st| {
        assert!(st.drafts.contains_key(&remote_id));
        assert!(
            st.mutations
                .iter()
                .any(|m| m.method == "POST" && m.path.ends_with("/drafts"))
        );
    });

    // 3. Editing the local draft and syncing uses `users.drafts.update` (not a duplicate create).
    local_draft.subject = "Local Draft V2".into();
    local_draft.body = "Updated version".into();
    archive.save_draft(&local_draft).expect("update draft");
    rw_client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("writable sync 2");
    server.with_state(|st| {
        let put_suffix = format!("/drafts/{remote_id}");
        assert!(
            st.mutations
                .iter()
                .any(|m| m.method == "PUT" && m.path.ends_with(&put_suffix)),
            "edited bound draft must call PUT /drafts/{{id}}"
        );
        let raw_str = String::from_utf8_lossy(&st.drafts[&remote_id].raw);
        assert!(raw_str.contains("Local Draft V2"));
    });

    // 4. Deleting the local draft queues remote deletion via `users.drafts.delete`.
    archive
        .discard_draft("local-draft-1")
        .expect("discard local draft");
    rw_client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("writable sync 3");
    server.with_state(|st| {
        assert!(
            !st.drafts.contains_key(&remote_id),
            "deleted local draft must be removed from Gmail"
        );
        let del_suffix = format!("/drafts/{remote_id}");
        assert!(
            st.mutations
                .iter()
                .any(|m| m.method == "DELETE" && m.path.ends_with(&del_suffix))
        );
    });
}

#[test]
fn widening_sync_window_backfills_older_mail_with_existing_cursor() {
    let server = FakeGmailServer::start(EMAIL, "tok");
    let now = now_ms();
    let day_ms: i64 = 86_400 * 1000;
    server.with_state(|st| {
        st.add_message(
            FakeMessage {
                id: "m_5d".into(),
                thread_id: "t1".into(),
                label_ids: vec!["INBOX".into()],
                internal_date_ms: now - 5 * day_ms,
                snippet: "5d".into(),
                raw: rfc5322("a@ex.com", EMAIL, "5 days old", "m5@ex.com", "5d"),
            },
            false,
        );
        st.add_message(
            FakeMessage {
                id: "m_45d".into(),
                thread_id: "t2".into(),
                label_ids: vec!["INBOX".into()],
                internal_date_ms: now - 45 * day_ms,
                snippet: "45d".into(),
                raw: rfc5322("a@ex.com", EMAIL, "45 days old", "m45@ex.com", "45d"),
            },
            false,
        );
        st.add_message(
            FakeMessage {
                id: "m_200d".into(),
                thread_id: "t3".into(),
                label_ids: vec!["INBOX".into()],
                internal_date_ms: now - 200 * day_ms,
                snippet: "200d".into(),
                raw: rfc5322("a@ex.com", EMAIL, "200 days old", "m200@ex.com", "200d"),
            },
            false,
        );
    });

    let dir = tempfile::tempdir().expect("tempdir");
    let mut archive = Archive::open(dir.path()).expect("archive");
    let blobs = FileBlobs::new(dir.path());
    let client = make_client(&server, "tok", false);

    // 1. Initial 14-day window sync -> only m_5d.
    client
        .sync_with_config(
            EMAIL,
            &mut archive,
            &blobs,
            SyncConfig { window_days: 14 },
            |_| {},
            || false,
        )
        .expect("14d sync");
    let inbox_id = archive
        .role_mailbox(EMAIL, MailboxRole::Inbox)
        .expect("inbox");
    assert_eq!(
        archive
            .page(
                &MailQuery {
                    mailbox: Some(inbox_id),
                    ..MailQuery::default()
                },
                50,
            )
            .expect("rows")
            .rows
            .len(),
        1
    );

    // 2. Widen to 90 days with existing historyId cursor -> backfills m_45d.
    client
        .sync_with_config(
            EMAIL,
            &mut archive,
            &blobs,
            SyncConfig { window_days: 90 },
            |_| {},
            || false,
        )
        .expect("90d sync");
    assert_eq!(
        archive
            .page(
                &MailQuery {
                    mailbox: Some(inbox_id),
                    ..MailQuery::default()
                },
                50,
            )
            .expect("rows")
            .rows
            .len(),
        2
    );

    // 3. Widen to all mail (window_days = 0) -> backfills m_200d and clears window_since.
    client
        .sync_with_config(
            EMAIL,
            &mut archive,
            &blobs,
            SyncConfig { window_days: 0 },
            |_| {},
            || false,
        )
        .expect("all mail sync");
    assert_eq!(
        archive
            .page(
                &MailQuery {
                    mailbox: Some(inbox_id),
                    ..MailQuery::default()
                },
                50,
            )
            .expect("rows")
            .rows
            .len(),
        3
    );
    assert!(
        archive.gmail_rest_state(EMAIL).expect("state").1.is_none(),
        "all-mail expansion should clear window_since to None"
    );
}

#[test]
fn connect_live_seeded_shares_quota_limiter_with_connect() {
    let account = Account::gmail_rest("shared-quota-user@gmail.com").expect("account");
    let secret = LoginSecret {
        bearer: true,
        value: SecretString::from("tok-initial"),
    };
    let c1 = Client::connect(&account, &secret).expect("connect");
    let c2 = Client::connect_live_seeded(&account, &secret).expect("connect_live_seeded");
    assert!(
        Arc::ptr_eq(c1.quota(), c2.quota()),
        "sync and delivery clients for the same account must share one QuotaLimiter"
    );
    c1.quota().record_backoff(Duration::from_secs(5));
    let stop = std::sync::atomic::AtomicBool::new(false);
    let err = c2.quota().acquire(
        moonmail_network::gmail_rest::Lane::Now,
        moonmail_network::gmail_rest::COST_RAW,
        &|| stop.swap(true, Ordering::AcqRel),
    );
    assert!(err.is_err(), "second client must honor backoff from first");
}

#[test]
fn protected_draft_claim_rejects_encrypted_or_edited_draft_before_upload() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut archive = Archive::open(dir.path()).expect("archive");

    let mut draft = Draft {
        id: "draft-protect".into(),
        account: EMAIL.into(),
        recipients: "bob@example.com".into(),
        subject: "Secret plan".into(),
        body: "Plaintext before toggle".into(),
        ..Draft::default()
    };
    archive.save_draft(&draft).expect("save draft");

    let (snapshot, revision) = archive
        .dirty_draft(EMAIL, 0)
        .expect("dirty_draft")
        .expect("draft should be dirty");

    // Simulate the user enabling encryption after `dirty_draft` read the snapshot
    // (even within the same second so `updated` may still equal `revision`).
    draft.protection = Some(moonmail_core::Protection {
        protocol: Some(moonmail_core::Protocol::OpenPgp),
        sign: false,
        encrypt: true,
    });
    archive.save_draft(&draft).expect("save encrypted draft");

    let claimed = archive
        .claim_gmail_rest_draft_upload(&snapshot, revision, "claim-protected@gmail.com")
        .expect("claim");
    assert!(
        !claimed,
        "claim must reject a draft whose protection.encrypt was enabled before send"
    );
    assert!(
        archive
            .gmail_rest_pending_draft_uploads(EMAIL)
            .expect("pending")
            .is_empty(),
        "rejected claim must not leave a pending upload record"
    );

    // Syncing must also never upload an encrypted draft.
    let server = FakeGmailServer::start(EMAIL, "tok");
    let blobs = FileBlobs::new(dir.path());
    let client = make_client(&server, "tok", !moonmail_network::READ_ONLY_BUILD);
    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("sync");
    server.with_state(|st| {
        assert!(
            st.mutations.is_empty() && st.drafts.is_empty(),
            "encrypted draft must never be uploaded to Gmail"
        );
    });
}

#[test]
fn interrupted_draft_create_reconciles_by_message_id_without_duplicating() {
    let server = FakeGmailServer::start(EMAIL, "tok");
    let dir = tempfile::tempdir().expect("tempdir");
    let mut archive = Archive::open(dir.path()).expect("archive");
    let blobs = FileBlobs::new(dir.path());

    let draft = Draft {
        id: "draft-interrupted".into(),
        account: EMAIL.into(),
        recipients: "bob@example.com".into(),
        subject: "Interrupted Draft".into(),
        body: "Created on server before response dropped".into(),
        ..Draft::default()
    };
    archive.save_draft(&draft).expect("save draft");

    let (snapshot, revision) = archive
        .dirty_draft(EMAIL, 0)
        .expect("dirty")
        .expect("dirty draft");
    let claimed_mid = "interrupted-upload-id@gmail.com";
    assert!(
        archive
            .claim_gmail_rest_draft_upload(&snapshot, revision, claimed_mid)
            .expect("claim")
    );

    // Simulate Gmail having saved the draft before the HTTP response was lost.
    server.with_state(|st| {
        st.drafts.insert(
            "remote_lost_ack".into(),
            FakeDraft {
                id: "remote_lost_ack".into(),
                message_id: "remote_lost_ack_msg".into(),
                thread_id: "th_draft".into(),
                raw: rfc5322(
                    EMAIL,
                    "bob@example.com",
                    "Interrupted Draft",
                    claimed_mid,
                    "Created on server before response dropped",
                ),
            },
        );
    });

    // Next sync must reconcile the remote copy to `draft-interrupted` instead of
    // importing a duplicate local draft or issuing a second POST /drafts.
    let client = make_client(&server, "tok", !moonmail_network::READ_ONLY_BUILD);
    client
        .sync(EMAIL, &mut archive, &blobs, |_| {}, || false)
        .expect("reconcile sync");

    let drafts = archive.drafts(None, 50).expect("drafts");
    assert_eq!(
        drafts.rows.len(),
        1,
        "interrupted draft must not duplicate locally"
    );
    assert_eq!(drafts.rows[0].id, "draft-interrupted");
    assert_eq!(
        archive
            .gmail_rest_draft_binding(EMAIL, "draft-interrupted")
            .expect("binding")
            .as_deref(),
        Some("remote_lost_ack")
    );
    assert!(
        archive
            .gmail_rest_pending_draft_uploads(EMAIL)
            .expect("pending cleared")
            .is_empty()
    );
    assert!(
        archive.dirty_draft(EMAIL, 0).expect("clean").is_none(),
        "reconciled draft should be marked clean"
    );
    server.with_state(|st| {
        assert_eq!(
            st.drafts.len(),
            1,
            "interrupted draft must not duplicate on Gmail"
        );
        assert!(
            !st.mutations
                .iter()
                .any(|m| m.method == "POST" && m.path.ends_with("/drafts")),
            "must not issue a duplicate POST /drafts"
        );
    });
}
