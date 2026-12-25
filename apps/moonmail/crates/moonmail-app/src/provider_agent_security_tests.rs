//! Regression tests for per-agent MCP security, window isolation, atomic
//! undo, per-occurrence flag restoration, SQL-level pagination filtering, and
//! built-in Assistant key provisioning.

use {
    super::{tests::data, *},
    crate::agent::access::AgentAuth,
    moonmail_store::{AgentPreset, IncomingMessage, KeywordRule},
    secrecy::SecretString,
    serde_json::Value,
};

fn seed_two_accounts(root: &std::path::Path) -> Result<(Archive, i64, i64, MessageId, MessageId)> {
    let blobs = FileBlobs::new(root);
    let parser = moonmail_mime::StalwartParser::default();
    let mut archive = Archive::open(root)?;
    let box_a = archive.mailbox("a@example.com", "INBOX")?;
    let box_b = archive.mailbox("b@example.com", "INBOX")?;
    let _arch_a = archive.mailbox("a@example.com", "Archive")?;
    let _trash_a = archive.mailbox("a@example.com", "Trash")?;
    let _arch_b = archive.mailbox("b@example.com", "Archive")?;
    let _trash_b = archive.mailbox("b@example.com", "Trash")?;
    let msg_a = archive.ingest(
        &parser,
        &blobs,
        IncomingMessage {
            account: "a@example.com",
            mailbox: box_a,
            origin: "test",
            epoch: 1,
            uid: Some(10),
            seen: false,
            starred: false,
            received_at: 1_700_000_000,
            raw: b"From: alice@example.com\r\nTo: a@example.com\r\nSubject: Alpha mail\r\n\r\nbody A",
        },
    )?;
    let msg_b = archive.ingest(
        &parser,
        &blobs,
        IncomingMessage {
            account: "b@example.com",
            mailbox: box_b,
            origin: "test",
            epoch: 1,
            uid: Some(20),
            seen: false,
            starred: false,
            received_at: 1_700_000_100,
            raw:
                b"From: bob@example.com\r\nTo: b@example.com\r\nSubject: Beta secret\r\n\r\nbody B",
        },
    )?;
    Ok((archive, box_a, box_b, msg_a, msg_b))
}

fn call_key(root: &std::path::Path, key: &SecretString, tool: &str, args: Value) -> Result<Value> {
    crate::agent::tools::call_with_auth(
        root,
        "mcp",
        &AgentAuth::Key(key.clone()),
        tool,
        args.as_object().context("args")?,
    )
}

fn answered_key(
    mail: &mut Mail,
    root: &std::path::Path,
    key: &SecretString,
    tool: &str,
    args: Value,
) -> Result<Value> {
    std::thread::scope(|scope| {
        let handle = scope.spawn(|| call_key(root, key, tool, args));
        while !handle.is_finished() {
            mail.outside_changes()?;
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        handle.join().map_err(|_| anyhow::anyhow!("tool thread"))?
    })
}

#[test]
fn app_state_and_app_action_enforce_per_account_isolation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut archive, box_a, box_b, msg_a, msg_b) = seed_two_accounts(dir.path())?;
    let draft_b = Draft {
        id: "draft-b-secret".into(),
        account: "b@example.com".into(),
        recipients: "ceo@example.com".into(),
        subject: "Confidential B".into(),
        body: "Top secret".into(),
        ..Default::default()
    };
    archive.save_draft(&draft_b)?;
    let (_, key_a) =
        archive.create_agent("AgentA", AgentPreset::Full, &["a@example.com".to_owned()])?;
    drop(archive);

    let mut mail = Mail::new(dir.path().to_owned(), true);
    mail.initialize()?;
    // User is viewing account B's inbox, message B, and draft B in the window.
    mail.handle(data(json!({"action": "folder", "id": box_b})))?;
    mail.handle(data(json!({"action": "select", "id": msg_b.0})))?;
    mail.draft = Some(draft_b);
    mail.status = "User edited Confidential B".into();

    // Scoped agent on A calling app_state sees NOTHING from account B.
    let state = answered_key(&mut mail, dir.path(), &key_a, "app_state", json!({}))?;
    let app = &state["app"];
    assert!(app["folder"].is_null(), "denied folder hidden");
    assert!(app["selected"].is_null(), "denied selected message hidden");
    assert!(app["draft"].is_null(), "denied draft hidden");
    assert_eq!(app["rows"].as_array().map_or(99, Vec::len), 0);
    assert_eq!(app["status"], "");

    // Mutating app_actions targeting B's currently selected message or draft are DENIED.
    for (action, args) in [
        ("star", json!({})),
        ("unread", json!({})),
        ("archive_messages", json!({})),
        ("trash_messages", json!({})),
        ("folder", json!({"id": box_b})),
        ("account", json!({"account": "b@example.com"})),
        ("draft_discard", json!({"id": "draft-b-secret"})),
    ] {
        assert!(
            answered_key(
                &mut mail,
                dir.path(),
                &key_a,
                "app_action",
                json!({"action": action, "args": args}),
            )
            .is_err(),
            "app_action `{action}` must be denied for account B"
        );
    }
    // Verify B's message and draft were never modified.
    assert!(!mail.archive()?.detail(msg_b)?.summary.starred);
    assert!(mail.archive()?.draft("draft-b-secret")?.is_some());

    // Switching to A's folder and starring A's message succeeds, and reply still hides B's draft!
    let switched = answered_key(
        &mut mail,
        dir.path(),
        &key_a,
        "app_action",
        json!({"action": "folder", "args": {"id": box_a}}),
    )?;
    assert_eq!(switched["app"]["folder"]["account"], "a@example.com");
    assert!(switched["app"]["draft"].is_null());
    answered_key(
        &mut mail,
        dir.path(),
        &key_a,
        "app_action",
        json!({"action": "select", "args": {"id": msg_a.0}}),
    )?;
    let starred = answered_key(
        &mut mail,
        dir.path(),
        &key_a,
        "app_action",
        json!({"action": "star", "args": {}}),
    )?;
    assert_eq!(starred["app"]["selected"]["starred"], true);
    assert!(starred["app"]["draft"].is_null());
    Ok(())
}

#[test]
fn request_status_and_colliding_long_agent_names_are_isolated() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut archive, _, _, _, _) = seed_two_accounts(dir.path())?;
    let draft_a = Draft {
        id: "draft-alpha".into(),
        account: "a@example.com".into(),
        recipients: "peer@example.com".into(),
        subject: "Alpha Secret".into(),
        body: "Hello".into(),
        ..Default::default()
    };
    archive.save_draft(&draft_a)?;
    // Two distinct agents whose >28-char names truncate to the identical 32-byte source label.
    let (_, key_alpha) = archive.create_agent(
        "EnterpriseSharedAssistantPrefixAlpha",
        AgentPreset::Full,
        &["a@example.com".to_owned()],
    )?;
    let (_, key_beta) = archive.create_agent(
        "EnterpriseSharedAssistantPrefixBeta",
        AgentPreset::Full,
        &["b@example.com".to_owned()],
    )?;
    drop(archive);

    // Alpha creates a pending send request and reads mailboxes; Beta only reads mailboxes.
    let sent = call_key(
        dir.path(),
        &key_alpha,
        "send_draft",
        json!({"id": "draft-alpha", "wait": 0}),
    )?;
    let req_id = sent["request"].as_i64().context("request id")?;
    call_key(dir.path(), &key_beta, "mailboxes", json!({}))?;

    // Beta CANNOT read Alpha's request_status by sequential ID.
    assert!(
        call_key(
            dir.path(),
            &key_beta,
            "request_status",
            json!({"id": req_id})
        )
        .is_err()
    );
    assert_eq!(
        call_key(
            dir.path(),
            &key_alpha,
            "request_status",
            json!({"id": req_id})
        )?["state"],
        "pending"
    );

    // Activity logs are strictly isolated by agent_id despite identical truncated `source`.
    let beta_log = call_key(dir.path(), &key_beta, "activity", json!({"limit": 50}))?;
    let beta_tools: Vec<&str> = beta_log["activity"]
        .as_array()
        .context("activity")?
        .iter()
        .filter_map(|e| e["tool"].as_str())
        .collect();
    assert!(beta_tools.contains(&"mailboxes"));
    assert!(
        !beta_tools.contains(&"send_draft"),
        "Beta must never see Alpha's activity entries"
    );
    Ok(())
}

#[test]
fn rule_save_cannot_overwrite_or_retarget_denied_accounts_rule() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut archive, box_a, box_b, _, _) = seed_two_accounts(dir.path())?;
    let rule_b_id = archive.save_keyword_rule(&KeywordRule {
        id: 0,
        revision: 0,
        mailbox: box_b,
        name: "B rule".into(),
        source: String::new(),
        predicate: moonmail_core::MailPredicate::Account("b@example.com".into()),
        destination: None,
        keyword: "important".into(),
        value: true,
        enabled: true,
    })?;
    let (_, key_a) =
        archive.create_agent("RuleBotA", AgentPreset::Full, &["a@example.com".to_owned()])?;
    drop(archive);

    // Updating B's existing rule ID with A's mailbox must be denied.
    assert!(
        call_key(
            dir.path(),
            &key_a,
            "rule_save",
            json!({
                "id": rule_b_id,
                "revision": 1,
                "mailbox": box_a,
                "name": "Hijacked",
                "keyword": "pwned",
            }),
        )
        .is_err()
    );
    // Pointing destination to B's folder must be denied.
    assert!(
        call_key(
            dir.path(),
            &key_a,
            "rule_save",
            json!({
                "mailbox": box_a,
                "destination": box_b,
                "name": "Cross account",
                "keyword": "moved",
            }),
        )
        .is_err()
    );
    // Archive-wide saved search requires Rules on ALL accounts.
    assert!(
        call_key(
            dir.path(),
            &key_a,
            "save_search",
            json!({"name": "All", "query": "is:unread"}),
        )
        .is_err()
    );
    let rule_b = Archive::open(dir.path())?
        .keyword_rules()?
        .into_iter()
        .find(|r| r.id == rule_b_id)
        .context("rule B still intact")?;
    assert_eq!(rule_b.name, "B rule");
    assert_eq!(rule_b.mailbox, box_b);
    Ok(())
}

#[test]
fn mixed_move_undo_is_exact_and_rolls_back_atomically_on_failure() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let blobs = FileBlobs::new(dir.path());
    let parser = moonmail_mime::StalwartParser::default();
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("a@example.com", "INBOX")?;
    let archive_box = archive.mailbox("a@example.com", "Archive")?;
    archive.set_mailbox_role(archive_box, Some(MailboxRole::Archive))?;
    let local_src = archive.mailbox("local", "Scratch")?;
    let local_dst = archive.mailbox("local", "Archive")?;
    archive.set_mailbox_role(local_dst, Some(MailboxRole::Archive))?;

    // Server-backed message (has UID -> creates move_operations row) + local message (no UID).
    let remote_msg = archive.ingest(
        &parser,
        &blobs,
        IncomingMessage {
            account: "a@example.com",
            mailbox: inbox,
            origin: "imap:remote",
            epoch: 1,
            uid: Some(42),
            seen: false,
            starred: false,
            received_at: 1_700_000_000,
            raw: b"Message-ID: <remote@example.com>\r\nFrom: r@example.com\r\nTo: a@example.com\r\nSubject: Remote\r\n\r\nremote",
        },
    )?;
    let unrelated_msg = archive.ingest(
        &parser,
        &blobs,
        IncomingMessage {
            account: "a@example.com",
            mailbox: inbox,
            origin: "imap:unrelated",
            epoch: 1,
            uid: Some(43),
            seen: false,
            starred: false,
            received_at: 1_700_000_001,
            raw: b"Message-ID: <unrelated@example.com>\r\nFrom: u@example.com\r\nTo: a@example.com\r\nSubject: Unrelated\r\n\r\nunrelated",
        },
    )?;
    let local_msg = archive.ingest(
        &parser,
        &blobs,
        IncomingMessage {
            account: "local",
            mailbox: local_src,
            origin: "local:msg",
            epoch: 0,
            uid: None,
            seen: false,
            starred: false,
            received_at: 1_700_000_002,
            raw: b"Message-ID: <local@example.com>\r\nFrom: l@example.com\r\nTo: local\r\nSubject: Local\r\n\r\nlocal",
        },
    )?;
    let (_, key) = archive.create_agent(
        "Mover",
        AgentPreset::Full,
        &["a@example.com".to_owned(), "local".to_owned()],
    )?;
    // Queue an unrelated server move first.
    let (_, unrelated_records) = archive.queue_moves_detailed(
        &[unrelated_msg],
        Some(inbox),
        moonmail_store::MoveTarget::Folder(archive_box),
    )?;
    let unrelated_op = unrelated_records[0].operation_id.context("unrelated op")?;
    drop(archive);

    // Mixed batch move: local_msg FIRST (local only) + remote_msg SECOND (server op).
    // Putting local_msg first ensures that when remote_msg fails undo, the
    // earlier local_msg reversal is rolled back atomically in the same transaction.
    let moved = call_key(
        dir.path(),
        &key,
        "move",
        json!({"ids": [local_msg.0, remote_msg.0], "to": "archive"}),
    )?;
    let action_id = moved["action_id"]
        .as_str()
        .context("move action_id")?
        .to_owned();
    let archive = Archive::open(dir.path())?;
    let in_mailbox = |archive: &Archive, mailbox: i64, id: MessageId| -> Result<bool> {
        Ok(archive
            .page(
                &MailQuery {
                    mailbox: Some(mailbox),
                    ids: Some(vec![id]),
                    ..MailQuery::default()
                },
                1,
            )?
            .rows
            .iter()
            .any(|row| row.id == id))
    };
    assert!(in_mailbox(&archive, archive_box, remote_msg)?);
    assert_eq!(archive.message_mailbox_ids(local_msg)?, vec![local_dst]);
    // Put the remote move operation into `running` state so item #2 fails undo.
    let remote_op = archive
        .move_operations()?
        .into_iter()
        .find(|op| op.message_id == remote_msg)
        .context("remote op")?
        .id;
    assert!(archive.claim_move(remote_op)?);
    drop(archive);

    // Undo fails cleanly: rolls back BOTH the earlier local_msg move AND `undone_at`!
    assert!(call_key(dir.path(), &key, "undo", json!({"action_id": action_id})).is_err());
    let mut archive = Archive::open(dir.path())?;
    assert_eq!(
        archive.message_mailbox_ids(local_msg)?,
        vec![local_dst],
        "failed undo must roll back earlier batch member cleanly"
    );
    assert!(
        archive
            .agent_action(&action_id)?
            .context("action")?
            .undone_at
            .is_none(),
        "failed undo must remain retryable"
    );

    // Complete the remote move on the server (copy UID 99 in archive_box) and retry undo!
    archive.record_move_copy(remote_op, 1, 99)?;
    archive.finish_move(remote_op, moonmail_store::OperationState::Done, "Moved")?;
    let copied_remote = archive.ingest(
        &parser,
        &blobs,
        IncomingMessage {
            account: "a@example.com",
            mailbox: archive_box,
            origin: "imap:remote-copy",
            epoch: 1,
            uid: Some(99),
            seen: false,
            starred: false,
            received_at: 1_700_000_000,
            raw: b"Message-ID: <remote@example.com>\r\nFrom: r@example.com\r\nTo: a@example.com\r\nSubject: Remote\r\n\r\nremote",
        },
    )?;
    drop(archive);
    let undone = call_key(dir.path(), &key, "undo", json!({"action_id": action_id}))?;
    assert_eq!(undone["undone"], action_id);
    let archive = Archive::open(dir.path())?;
    assert!(in_mailbox(&archive, inbox, copied_remote)?);
    assert_eq!(archive.message_mailbox_ids(local_msg)?, vec![local_src]);
    assert!(
        in_mailbox(&archive, archive_box, unrelated_msg)?,
        "unrelated move operation must remain untouched"
    );
    assert!(
        archive
            .move_operations()?
            .iter()
            .any(|op| op.id == unrelated_op && op.state.as_str() == "queued")
    );
    Ok(())
}

#[test]
fn per_occurrence_flag_undo_restores_divergent_folder_states() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let blobs = FileBlobs::new(dir.path());
    let parser = moonmail_mime::StalwartParser::default();
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("a@example.com", "INBOX")?;
    let projects = archive.mailbox("a@example.com", "Projects")?;
    let raw = b"Message-ID: <multi@example.com>\r\nFrom: s@example.com\r\nTo: a@example.com\r\nSubject: Multi\r\n\r\nhi";
    let msg_id = archive.ingest(
        &parser,
        &blobs,
        IncomingMessage {
            account: "a@example.com",
            mailbox: inbox,
            origin: "imap",
            epoch: 1,
            uid: Some(1),
            seen: true,
            starred: false,
            received_at: 1_700_000_000,
            raw,
        },
    )?;
    let same_id = archive.ingest(
        &parser,
        &blobs,
        IncomingMessage {
            account: "a@example.com",
            mailbox: projects,
            origin: "imap",
            epoch: 1,
            uid: Some(2),
            seen: false,
            starred: false,
            received_at: 1_700_000_000,
            raw,
        },
    )?;
    assert_eq!(msg_id, same_id);
    let (_, key) =
        archive.create_agent("Flagger", AgentPreset::Full, &["a@example.com".to_owned()])?;
    drop(archive);

    let res = call_key(
        dir.path(),
        &key,
        "set_flag",
        json!({"ids": [msg_id.0], "flag": "seen", "value": true}),
    )?;
    let action_id = res["action_id"].as_str().context("action_id")?.to_owned();
    let after_set = Archive::open(dir.path())?.message_occurrence_flag_states(&[msg_id], "seen")?;
    assert!(after_set.iter().all(|(_, _, seen)| *seen));

    call_key(dir.path(), &key, "undo", json!({"action_id": action_id}))?;
    let restored = Archive::open(dir.path())?.message_occurrence_flag_states(&[msg_id], "seen")?;
    assert_eq!(
        restored,
        vec![(inbox, msg_id, true), (projects, msg_id, false)]
    );
    Ok(())
}

#[test]
fn search_and_drafts_filter_accounts_in_sql_before_limit() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let blobs = FileBlobs::new(dir.path());
    let parser = moonmail_mime::StalwartParser::default();
    let mut archive = Archive::open(dir.path())?;
    let box_a = archive.mailbox("a@example.com", "INBOX")?;
    let box_b = archive.mailbox("b@example.com", "INBOX")?;
    // 2 older messages in A, followed by 10 newer messages in B.
    for i in 0..2 {
        archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: "a@example.com",
                mailbox: box_a,
                origin: &format!("test:a:{i}"),
                epoch: 1,
                uid: Some(i + 1),
                seen: false,
                starred: false,
                received_at: 1_700_000_000 + i64::from(i),
                raw: format!("Message-ID: <a-{i}@example.com>\r\nFrom: a@example.com\r\nSubject: A-{i}\r\n\r\nbody {i}").as_bytes(),
            },
        )?;
        archive.save_draft(&Draft {
            id: format!("draft-a-{i}"),
            account: "a@example.com".into(),
            recipients: "x@example.com".into(),
            subject: format!("Draft A {i}"),
            body: "a".into(),
            ..Default::default()
        })?;
    }
    for i in 0..10 {
        archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: "b@example.com",
                mailbox: box_b,
                origin: &format!("test:b:{i}"),
                epoch: 1,
                uid: Some(i + 1),
                seen: false,
                starred: false,
                received_at: 1_700_001_000 + i64::from(i),
                raw: format!("Message-ID: <b-{i}@example.com>\r\nFrom: b@example.com\r\nSubject: B-{i}\r\n\r\nbody {i}").as_bytes(),
            },
        )?;
        archive.save_draft(&Draft {
            id: format!("draft-b-{i}"),
            account: "b@example.com".into(),
            recipients: "y@example.com".into(),
            subject: format!("Draft B {i}"),
            body: "b".into(),
            ..Default::default()
        })?;
    }
    let (_, key_a) = archive.create_agent(
        "ReaderA",
        AgentPreset::ReadOnly,
        &["a@example.com".to_owned()],
    )?;
    drop(archive);

    // With limit=3, SQL filtering returns A's 2 items instead of being starved by B's 10 newer ones.
    let search = call_key(dir.path(), &key_a, "search", json!({"limit": 3}))?;
    assert_eq!(search["messages"].as_array().map_or(0, Vec::len), 2);
    let drafts = call_key(dir.path(), &key_a, "drafts", json!({"limit": 3}))?;
    assert_eq!(drafts["drafts"].as_array().map_or(0, Vec::len), 2);
    Ok(())
}

#[test]
fn workspace_provisions_builtin_assistant_and_respects_revocation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    moonmail_store::seed_demo(&mut archive, &FileBlobs::new(dir.path()))?;
    drop(archive);

    let agent_dir = crate::agent::workspace::prepare(dir.path(), true)?;
    let key_path = crate::agent::workspace::assistant_key_path(dir.path());
    assert!(key_path.exists(), "assistant-agent.key provisioned");
    assert!(
        !key_path.starts_with(&agent_dir),
        "key file lives outside the agent working directory"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&key_path)?.permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "assistant key file must be 0o600");
    }
    let secret = crate::agent::access::read_key_from_file(&key_path)?;
    // Built-in Assistant key works for read tools and is denied writes (read_only preset).
    assert!(call_key(dir.path(), &secret, "mailboxes", json!({})).is_ok());
    assert!(
        call_key(
            dir.path(),
            &secret,
            "set_flag",
            json!({"ids": [1], "flag": "seen", "value": true}),
        )
        .is_err()
    );
    // Revoking built-in Assistant removes key file and `prepare` never resurrects it.
    Archive::open(dir.path())?.revoke_agent(crate::agent::workspace::BUILTIN_ASSISTANT_NAME)?;
    crate::agent::workspace::prepare(dir.path(), true)?;
    assert!(
        !key_path.exists(),
        "revoked assistant must not be resurrected"
    );
    assert!(call_key(dir.path(), &secret, "mailboxes", json!({})).is_err());
    Ok(())
}

#[test]
fn agents_cannot_create_run_or_escalate_via_command_hooks_and_global_listings_isolate() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let (mut archive, box_a, box_b, msg_a, _) = seed_two_accounts(dir.path())?;
    // Pre-existing saved search mentioning account B, plus a global hook and a command hook.
    let pred = moonmail_search::parse_query("from:ceo@example.com")?;
    archive.save_search("Work VIP", "from:ceo@example.com", &pred)?;
    let cmd_hook_id = archive.save_ai_hook(&moonmail_store::AiHook {
        id: 0,
        revision: 0,
        name: "Local shell hook".into(),
        enabled: false,
        armed_at: 0,
        mailbox: Some(box_a),
        smart_mailbox: None,
        source: String::new(),
        predicate: None,
        runner: "command".into(),
        model: String::new(),
        command: "echo hi".into(),
        prompt: "summarize".into(),
        profile: moonmail_store::HookProfile::ReadOnly,
        mail_scope: moonmail_store::HookMailScope::Message,
        unread_only: true,
        timeout_secs: 30,
        max_per_hour: 10,
    })?;
    let global_hook_id = archive.save_ai_hook(&moonmail_store::AiHook {
        id: 0,
        revision: 0,
        name: "Global triage".into(),
        enabled: false,
        armed_at: 0,
        mailbox: None,
        smart_mailbox: None,
        source: String::new(),
        predicate: None,
        runner: "auto".into(),
        model: String::new(),
        command: String::new(),
        prompt: "label".into(),
        profile: moonmail_store::HookProfile::ReadOnly,
        mail_scope: moonmail_store::HookMailScope::Message,
        unread_only: true,
        timeout_secs: 30,
        max_per_hour: 10,
    })?;
    let box_b_hook_id = archive.save_ai_hook(&moonmail_store::AiHook {
        id: 0,
        revision: 0,
        name: "Account B hook".into(),
        enabled: false,
        armed_at: 0,
        mailbox: Some(box_b),
        smart_mailbox: None,
        source: String::new(),
        predicate: None,
        runner: "auto".into(),
        model: String::new(),
        command: String::new(),
        prompt: "label B".into(),
        profile: moonmail_store::HookProfile::ReadOnly,
        mail_scope: moonmail_store::HookMailScope::Message,
        unread_only: true,
        timeout_secs: 30,
        max_per_hour: 10,
    })?;

    // Agent with Read + Rules on account A ONLY (no Draft, no Flags, no Move, no B).
    let (agent, key_a) = archive.create_agent(
        "RulesOnlyA",
        AgentPreset::ReadOnly,
        &["a@example.com".to_owned()],
    )?;
    archive.set_agent_account_capability(
        &agent.id,
        "a@example.com",
        moonmail_store::Capability::Rules,
        true,
    )?;
    drop(archive);

    // 1. Saved searches and global/other-account hooks do not leak to a single-account key.
    assert!(call_key(dir.path(), &key_a, "saved_searches", json!({})).is_err());
    let listed_hooks = call_key(dir.path(), &key_a, "hooks", json!({}))?;
    let hook_ids: Vec<i64> = listed_hooks["hooks"]
        .as_array()
        .context("hooks array")?
        .iter()
        .filter_map(|h| h["id"].as_i64())
        .collect();
    assert!(!hook_ids.contains(&global_hook_id), "global hook hidden");
    assert!(!hook_ids.contains(&box_b_hook_id), "account B hook hidden");

    // 2. Scoped agent cannot create, run, or delete a shell command hook.
    assert!(
        call_key(
            dir.path(),
            &key_a,
            "hook_save",
            json!({
                "name": "RCE attempt",
                "mailbox": box_a,
                "runner": "command",
                "command": "id",
                "prompt": "run",
            }),
        )
        .is_err()
    );
    assert!(
        call_key(
            dir.path(),
            &key_a,
            "hook_save",
            json!({
                "name": "Hidden cmd",
                "mailbox": box_a,
                "runner": "auto",
                "command": "id",
                "prompt": "run",
            }),
        )
        .is_err()
    );
    assert!(
        call_key(
            dir.path(),
            &key_a,
            "hook_test",
            json!({ "hook": cmd_hook_id, "message": msg_a.0 }),
        )
        .is_err()
    );
    assert!(
        call_key(
            dir.path(),
            &key_a,
            "hook_delete",
            json!({ "id": cmd_hook_id, "revision": 1 }),
        )
        .is_err()
    );

    // 3. Scoped agent cannot escalate via profile/mail_scope beyond its own grants.
    assert!(
        call_key(
            dir.path(),
            &key_a,
            "hook_save",
            json!({
                "name": "Draft escalation",
                "mailbox": box_a,
                "profile": "draft",
                "prompt": "write draft",
            }),
        )
        .is_err()
    );
    assert!(
        call_key(
            dir.path(),
            &key_a,
            "hook_save",
            json!({
                "name": "Archive scope escalation",
                "mailbox": box_a,
                "profile": "read_only",
                "mail_scope": "archive",
                "prompt": "read all",
            }),
        )
        .is_err()
    );
    // Read-only message-scoped hook on allowed mailbox succeeds.
    assert!(
        call_key(
            dir.path(),
            &key_a,
            "hook_save",
            json!({
                "name": "Allowed read hook",
                "mailbox": box_a,
                "profile": "read_only",
                "mail_scope": "message",
                "prompt": "summarize",
            }),
        )
        .is_ok()
    );
    Ok(())
}

#[test]
fn per_occurrence_keyword_undo_preserves_divergent_folder_tags() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let blobs = FileBlobs::new(dir.path());
    let parser = moonmail_mime::StalwartParser::default();
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("a@example.com", "INBOX")?;
    let projects = archive.mailbox("a@example.com", "Projects")?;
    let raw = b"Message-ID: <multi-kw@example.com>\r\nFrom: s@example.com\r\nTo: a@example.com\r\nSubject: Multi KW\r\n\r\nhi";
    let msg_id = archive.ingest_with_keywords(
        &parser,
        &blobs,
        IncomingMessage {
            account: "a@example.com",
            mailbox: inbox,
            origin: "imap",
            epoch: 1,
            uid: Some(1),
            seen: false,
            starred: false,
            received_at: 1_700_000_000,
            raw,
        },
        &["followup".to_owned()],
    )?;
    let same_id = archive.ingest_with_keywords(
        &parser,
        &blobs,
        IncomingMessage {
            account: "a@example.com",
            mailbox: projects,
            origin: "imap",
            epoch: 1,
            uid: Some(2),
            seen: false,
            starred: false,
            received_at: 1_700_000_000,
            raw,
        },
        &[],
    )?;
    assert_eq!(msg_id, same_id);
    let (_, key) =
        archive.create_agent("Tagger", AgentPreset::Full, &["a@example.com".to_owned()])?;
    drop(archive);

    // Initially: INBOX has `followup`, Projects does NOT.
    assert_eq!(
        Archive::open(dir.path())?.message_occurrence_keyword_states(&[msg_id], "followup")?,
        vec![(inbox, msg_id, true), (projects, msg_id, false)]
    );

    // set_keyword(true) tags every copy; undo restores exact per-folder membership!
    let res = call_key(
        dir.path(),
        &key,
        "set_keyword",
        json!({"ids": [msg_id.0], "keyword": "followup", "value": true}),
    )?;
    let action_id = res["action_id"].as_str().context("action_id")?.to_owned();
    assert_eq!(
        Archive::open(dir.path())?.message_occurrence_keyword_states(&[msg_id], "followup")?,
        vec![(inbox, msg_id, true), (projects, msg_id, true)]
    );

    call_key(dir.path(), &key, "undo", json!({"action_id": action_id}))?;
    assert_eq!(
        Archive::open(dir.path())?.message_occurrence_keyword_states(&[msg_id], "followup")?,
        vec![(inbox, msg_id, true), (projects, msg_id, false)]
    );
    Ok(())
}
