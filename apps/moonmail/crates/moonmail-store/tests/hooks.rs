use {
    moonmail_core::MailboxRole,
    moonmail_mime::StalwartParser,
    moonmail_store::{
        AiHook, Archive, FileBlobs, HookMailScope, HookProfile, HookRunState, IncomingMessage,
    },
    std::time::{SystemTime, UNIX_EPOCH},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(1_700_000_000)
}

fn ingest(
    archive: &mut Archive,
    blobs: &FileBlobs,
    mailbox: i64,
    uid: u32,
    subject: &str,
    seen: bool,
    received_at: i64,
) -> Result<moonmail_core::MessageId, Box<dyn std::error::Error>> {
    let raw = format!(
        "From: Alice <alice@example.org>\r\nTo: me@example.org\r\nSubject: {subject}\r\nDate: Fri, 19 Dec 2026 10:00:00 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nBody for {subject}"
    );
    Ok(archive.ingest(
        &StalwartParser::default(),
        blobs,
        IncomingMessage {
            account: "me@example.org",
            mailbox,
            origin: &format!("uid-{uid}"),
            epoch: 1,
            uid: Some(uid),
            seen,
            starred: false,
            received_at,
            raw: raw.as_bytes(),
        },
    )?)
}

fn sample_hook(
    name: &str,
    mailbox: Option<i64>,
    enabled: bool,
    armed_at: i64,
) -> Result<AiHook, Box<dyn std::error::Error>> {
    Ok(AiHook {
        id: 0,
        revision: 0,
        name: name.into(),
        enabled,
        armed_at,
        mailbox,
        smart_mailbox: None,
        source: "subject:invoice".into(),
        predicate: Some(moonmail_search::parse_query("subject:invoice")?),
        runner: "auto".into(),
        model: String::new(),
        command: String::new(),
        prompt: "Summarize the invoice and tag it.".into(),
        profile: HookProfile::Triage,
        mail_scope: HookMailScope::Message,
        unread_only: true,
        timeout_secs: 60,
        max_per_hour: 20,
    })
}

#[test]
fn mail_events_and_armed_hooks_filter_history_seen_and_predicates() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let inbox = archive.mailbox("me@example.org", "INBOX")?;
    archive.mailbox_server_role(inbox, Some(MailboxRole::Inbox))?;
    let other = archive.mailbox("me@example.org", "Archive")?;

    let now = now_unix();
    let hook_id = archive.save_ai_hook(&sample_hook("Invoice triage", None, true, now)?)?;

    // Historical message predating armed_at is recorded in mail_events as initial_sync,
    // and never queued for automatic AI execution.
    let _old = ingest(
        &mut archive,
        &blobs,
        inbox,
        1,
        "Q1 invoice",
        false,
        now - 100_000,
    )?;
    assert!(archive.next_ai_hook_job()?.is_none());

    // Already-read arrival is skipped when unread_only is true.
    let _seen = ingest(&mut archive, &blobs, inbox, 2, "Q2 invoice", true, now)?;
    assert!(archive.next_ai_hook_job()?.is_none());

    // Wrong folder (not Inbox) is skipped.
    let _archived = ingest(&mut archive, &blobs, other, 3, "Q3 invoice", false, now)?;
    assert!(archive.next_ai_hook_job()?.is_none());

    // Non-matching subject predicate is skipped.
    let _hello = ingest(&mut archive, &blobs, inbox, 4, "Lunch plans", false, now)?;
    assert!(archive.next_ai_hook_job()?.is_none());

    // Fresh unread matching inbox arrival is queued.
    let fresh = ingest(&mut archive, &blobs, inbox, 5, "Q4 invoice", false, now)?;
    let job = archive.next_ai_hook_job()?.ok_or("expected queued job")?;
    assert_eq!(job.hook.id, hook_id);
    assert_eq!(job.message_id, fresh);
    assert!(!job.manual);

    // mail_events cursor skips initial_sync unless requested.
    let fresh_events = archive.mail_events_after(0, Some(inbox), None, false, 50)?;
    assert_eq!(fresh_events.len(), 3);
    assert_eq!(
        fresh_events.last().ok_or("missing last event")?.message_id,
        fresh
    );

    let all_events = archive.mail_events_after(0, Some(inbox), None, true, 50)?;
    assert_eq!(all_events.len(), 4);
    assert!(all_events[0].initial_sync);
    Ok(())
}

#[test]
fn hook_run_tokens_verify_while_running_and_revoke_on_finish_or_recovery() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let inbox = archive.mailbox("me@example.org", "INBOX")?;
    let now = now_unix();
    let msg = ingest(
        &mut archive,
        &blobs,
        inbox,
        10,
        "Invoice #42",
        true,
        now - 10_000,
    )?;

    // Disabled hook still allows explicit manual test runs even on old read messages.
    let hook_id = archive.save_ai_hook(&sample_hook("Manual test", Some(inbox), false, 0)?)?;
    archive.enqueue_manual_hook(hook_id, msg)?;
    let job = archive.next_ai_hook_job()?.ok_or("expected manual job")?;
    assert!(job.manual);

    let secret = "super-secret-random-token-value";
    let run_id = archive
        .start_ai_hook_run(&job, "opencode", secret)?
        .ok_or("expected run to start")?;
    assert!(archive.next_ai_hook_job()?.is_none());

    let grant = archive
        .verify_hook_token(run_id, secret)?
        .ok_or("expected valid token grant")?;
    assert_eq!(grant.hook_id, hook_id);
    assert_eq!(grant.message_id, msg);
    assert_eq!(grant.profile, HookProfile::Triage);
    assert!(archive.verify_hook_token(run_id, "wrong-secret")?.is_none());

    archive.record_hook_summary(run_id, "Tagged invoice and verified sender.")?;
    archive.append_hook_action(run_id, "set_keyword invoice")?;
    archive.finish_ai_hook_run(run_id, HookRunState::Done, None, "", Some("sess-1"))?;

    // Token is immediately revoked once finished.
    assert!(archive.verify_hook_token(run_id, secret)?.is_none());

    let runs = archive.message_hook_runs(msg, 10)?;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].state.as_str(), "done");
    assert_eq!(runs[0].summary, "Tagged invoice and verified sender.");
    assert_eq!(runs[0].actions, vec!["set_keyword invoice"]);
    assert_eq!(runs[0].session_id.as_deref(), Some("sess-1"));

    // Interrupted runs recover cleanly and revoke tokens.
    archive.enqueue_manual_hook(hook_id, msg)?;
    let job2 = archive.next_ai_hook_job()?.ok_or("expected second job")?;
    let run2 = archive
        .start_ai_hook_run(&job2, "claude", "secret-2")?
        .ok_or("expected run2")?;
    assert_eq!(archive.recover_interrupted_hook_runs()?, 1);
    assert!(archive.verify_hook_token(run2, "secret-2")?.is_none());
    let runs = archive.message_hook_runs(msg, 10)?;
    assert_eq!(runs[0].state.as_str(), "failed");
    Ok(())
}

#[test]
fn smart_hooks_enforce_predicate_block_search_deletion_and_cancelled_jobs_skip() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let inbox = archive.mailbox("me@example.org", "INBOX")?;
    let now = now_unix();

    let search_id = archive.save_search(
        "Unread mail",
        "is:unread",
        &moonmail_search::parse_query("is:unread")?,
    )?;
    let mut hook = sample_hook("Smart invoice", None, true, now)?;
    hook.smart_mailbox = Some(search_id);
    let hook_id = archive.save_ai_hook(&hook)?;

    // Deleting a saved search referenced by a hook must fail rather than broadening it.
    assert!(archive.delete_search(search_id).is_err());

    // Smart-mailbox hook still enforces its own subject predicate on entry.
    let _non_invoice = ingest(&mut archive, &blobs, inbox, 20, "Weekly notes", false, now)?;
    assert!(archive.next_ai_hook_job()?.is_none());

    let invoice = ingest(&mut archive, &blobs, inbox, 21, "March invoice", false, now)?;
    let job = archive.next_ai_hook_job()?.ok_or("expected invoice job")?;
    assert_eq!(job.message_id, invoice);

    // Disabling the hook after peeking prevents start_ai_hook_run from launching it.
    let mut current = archive.ai_hook(hook_id)?.ok_or("hook")?;
    current.enabled = false;
    archive.save_ai_hook(&current)?;
    assert!(
        archive
            .start_ai_hook_run(&job, "opencode", "sec")?
            .is_none()
    );
    Ok(())
}

#[test]
fn set_seen_for_ids_is_atomic_across_more_than_100_messages() -> TestResult {
    use moonmail_core::{MailQuery, MailRepository};

    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let inbox = archive.mailbox("me@example.org", "INBOX")?;
    let other = archive.mailbox("me@example.org", "Archive")?;
    let now = now_unix();

    let mut ids = Vec::with_capacity(105);
    for uid in 1..=105u32 {
        let id = ingest(
            &mut archive,
            &blobs,
            inbox,
            uid,
            &format!("Thread msg {uid}"),
            false,
            now,
        )?;
        ids.push(id);
    }

    // Put a pending move on the 105th message (past the 100-message boundary).
    archive.queue_moves(
        &[ids[104]],
        Some(inbox),
        moonmail_store::MoveTarget::Folder(other),
    )?;
    assert!(archive.set_seen_for_ids(&ids, true).is_err());

    // None of the earlier 104 messages may have been partially updated.
    let page = archive.page(
        &MailQuery {
            mailbox: Some(inbox),
            ..MailQuery::default()
        },
        200,
    )?;
    assert_eq!(page.rows.len(), 104);
    assert!(
        page.rows.iter().all(|row| row.unread),
        "failed set_seen_for_ids must not leave earlier messages marked read"
    );

    // Without the moving message, all 104 commit together in one call.
    assert_eq!(archive.set_seen_for_ids(&ids[..104], true)?, 104);
    let after = archive.page(
        &MailQuery {
            mailbox: Some(inbox),
            ..MailQuery::default()
        },
        200,
    )?;
    assert!(after.rows.iter().all(|row| !row.unread));
    Ok(())
}
