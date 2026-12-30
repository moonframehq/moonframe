use {
    super::*,
    moonmail_core::MailPredicate,
    moonmail_store::IncomingMessage,
    std::{
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        time::{Duration, Instant},
    },
};

struct Env {
    dir: tempfile::TempDir,
    blobs: FileBlobs,
    archive: Archive,
    email: &'static str,
    inbox: i64,
}

impl Env {
    fn new(email: &'static str) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let archive = Archive::open(dir.path())?;
        let inbox = archive.mailbox(email, "INBOX")?;
        archive.mailbox_server_role(inbox, Some(MailboxRole::Inbox))?;
        Ok(Self {
            dir,
            blobs,
            archive,
            email,
            inbox,
        })
    }

    fn seed(
        &mut self,
        origin: &str,
        seen: bool,
        ts: i64,
        from: (&str, &str),
        hdrs: &str,
    ) -> Result<()> {
        self.seed_in(self.email, self.inbox, origin, seen, ts, from, hdrs, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_in(
        &mut self,
        account: &str,
        mailbox: i64,
        origin: &str,
        seen: bool,
        ts: i64,
        from: (&str, &str),
        hdrs: &str,
        record_sub: bool,
    ) -> Result<()> {
        let raw = format!(
            "From: {} <{}>\r\nTo: {account}\r\nSubject: {origin}\r\nMessage-ID: <{origin}@x>\r\n{hdrs}\r\nBody",
            from.0, from.1
        );
        let id = self.archive.ingest(
            &moonmail_mime::StalwartParser::default(),
            &self.blobs,
            IncomingMessage {
                account,
                mailbox,
                origin,
                epoch: 0,
                uid: None,
                seen,
                starred: false,
                received_at: ts,
                raw: raw.as_bytes(),
            },
        )?;
        if record_sub && let Some(sub) = extract_subscription(raw.as_bytes(), from.0, from.1) {
            self.archive.record_message_subscription(id, &sub)?;
        }
        Ok(())
    }
}

fn wait_one_click(state: &mut SubscriptionsState, archive: &mut Archive) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.is_running() {
        if state.poll_one_click(archive)? {
            return Ok(());
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for one-click worker"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

#[test]
fn confirmation_separates_methods_and_readonly_accounts_cannot_fire_one_click_posts() -> Result<()>
{
    let mut env = Env::new("reader@example.org")?;
    let mut account = Account::fastmail(env.email)?;
    account.read_only = true;
    account.save(env.dir.path())?;

    let oc = ("Promo", "promo@oneclick.example");
    for i in 1..=3 {
        let h = format!(
            "List-Unsubscribe: <https://unsub.oneclick.example/u/{i}>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n"
        );
        env.seed(&format!("oc{i}"), false, 100 + i, oc, &h)?;
    }
    let w = ("Blog", "news@blog.example");
    let m = ("Club", "club@club.example");
    let l = ("Dev", "dev@lists.example");
    env.seed(
        "w1",
        true,
        200,
        w,
        "List-Unsubscribe: <https://blog.example/unsub>\r\n",
    )?;
    env.seed(
        "m1",
        true,
        300,
        m,
        "List-Unsubscribe: <mailto:leave@club.example?subject=Bye>\r\n",
    )?;
    env.seed("l1", true, 400, l, "List-Id: Dev <dev.lists.example>\r\n")?;

    let mut state = SubscriptionsState::default();
    state.refresh(&env.archive)?;
    assert_eq!((state.items.len(), state.rarely_read_count), (4, 1));
    let keys: Vec<_> = state.items.iter().map(|i| i.sender_key.clone()).collect();
    let p = state
        .prepare_confirmation(&env.archive, &keys, true)?
        .clone();
    assert_eq!(p.hosts, vec!["unsub.oneclick.example"]);
    assert_eq!(
        (
            p.one_click.len(),
            p.web.len(),
            p.mailto.len(),
            p.no_method.len(),
            p.existing_inbox_count
        ),
        (1, 1, 1, 1, 6)
    );
    assert_eq!(p.web[0].sender_key, w.1);
    assert_eq!(p.mailto[0].sender_key, m.1);
    assert_eq!(p.no_method[0].sender_key, "dev.lists.example");

    let calls = Arc::new(AtomicUsize::new(0));
    let try_confirm = |s: &mut SubscriptionsState, hosts: &[String], demo: bool| {
        let c = Arc::clone(&calls);
        s.confirm_one_click_with(env.dir.path(), hosts, demo, Arc::new(|| {}), move |_, _| {
            c.fetch_add(1, Ordering::SeqCst);
            Ok(200)
        })
    };
    assert!(try_confirm(&mut state, &["other.example".into()], false).is_err());
    assert!(try_confirm(&mut state, &p.hosts, false).is_err());
    assert_eq!(
        (calls.load(Ordering::SeqCst), state.is_running()),
        (0, false)
    );

    account.read_only = false;
    account.save(env.dir.path())?;
    assert!(try_confirm(&mut state, &p.hosts, true).is_err());
    Ok(())
}

#[test]
fn select_rarely_read_approve_auto_archive_and_restore_disables_rules() -> Result<()> {
    let mut env = Env::new("me@example.org")?;
    let arch = env.archive.mailbox(env.email, "Archive")?;
    env.archive
        .mailbox_server_role(arch, Some(MailboxRole::Archive))?;
    let noisy = ("Alerts", "alerts@noisy.example");
    let good = ("Digest", "digest@good.example");
    for i in 1..=4 {
        let h = format!(
            "List-Id: Alerts <alerts.noisy.example>\r\nList-Unsubscribe: <https://noisy.example/u/{i}>\r\n"
        );
        env.seed(&format!("a{i}"), false, 100 + i, noisy, &h)?;
    }
    env.seed(
        "g1",
        true,
        200,
        good,
        "List-Unsubscribe: <https://good.example/u>\r\n",
    )?;

    let mut state = SubscriptionsState::default();
    state.refresh(&env.archive)?;
    assert_eq!(state.select_rarely_read(), 1);
    assert!(state.selected.contains("alerts.noisy.example"));

    let auto = state.auto_archive_future(&mut env.archive, &[], true)?;
    assert_eq!((auto.rules_linked, auto.messages_queued), (1, 4));
    let rules = env.archive.keyword_rules()?;
    assert_eq!(rules.len(), 1);
    assert!(rules[0].enabled);
    assert_eq!(
        (rules[0].mailbox, rules[0].destination),
        (env.inbox, Some(arch))
    );
    assert_eq!(
        rules[0].predicate,
        MailPredicate::List("alerts.noisy.example".into())
    );

    // Restoring disables the linked archive rule so future mail stays in Inbox.
    state.restore(&mut env.archive, &["alerts.noisy.example".into()])?;
    let rules_after = env.archive.keyword_rules()?;
    assert_eq!(rules_after.len(), 1);
    assert!(
        !rules_after[0].enabled,
        "restoring an auto-archived sender must disable its linked archive rule"
    );
    assert!(
        env.archive
            .subscription_rule_ids("alerts.noisy.example")?
            .is_empty()
    );
    env.seed(
        "a5",
        false,
        500,
        noisy,
        "List-Id: Alerts <alerts.noisy.example>\r\nList-Unsubscribe: <https://noisy.example/u/5>\r\n",
    )?;
    assert_eq!(
        env.archive
            .subscription_message_ids("alerts.noisy.example", true, 50)?
            .len(),
        1,
        "newly ingested message must remain in Inbox after restore (previous 4 were archived)"
    );

    state.approve(&mut env.archive, &[good.1.into()])?;
    let snap = state.snapshot(false);
    assert_eq!(snap["counts"]["unhandled"], 1);
    assert_eq!(snap["counts"]["done"], 1);
    Ok(())
}

#[test]
fn backfill_auto_continues_across_multiple_batches_until_zero() -> Result<()> {
    let mut env = Env::new("me@example.org")?;
    for i in 1..=5 {
        let h = format!("List-Unsubscribe: <https://lists.example/u/{i}>\r\n");
        let (s, a) = (format!("B{i}"), format!("b{i}@lists.example"));
        env.seed_in(
            env.email,
            env.inbox,
            &format!("b{i}"),
            false,
            100 + i,
            (&s, &a),
            &h,
            false,
        )?;
    }
    // Simulate a pre-existing archive opening after messages were already ingested.
    let conn = rusqlite::Connection::open(env.dir.path().join("archive.sqlite3"))?;
    conn.execute_batch("DELETE FROM message_unsubscribe; DELETE FROM subscription_backfill;")?;
    drop(conn);
    let root = env.dir.path().to_path_buf();
    env.archive = Archive::open(&root)?;

    let mut state = SubscriptionsState {
        backfill_batch_limit: 2,
        ..Default::default()
    };
    state.refresh(&env.archive)?;
    assert_eq!(state.items.len(), 0);
    assert_eq!(state.backfill_remaining, 5);

    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    assert!(state.start_backfill(root.clone(), None, Arc::clone(&wake)));

    // Poll until backfill finishes without ever manually calling start_backfill again.
    let mut batches_completed = 0usize;
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.is_backfilling() {
        if state.poll_backfill(&env.archive, &root, None, &wake)? {
            batches_completed += 1;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for multi-batch backfill"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        batches_completed, 3,
        "5 messages at batch size 2 should run 3 batches automatically"
    );
    assert_eq!(state.backfill_remaining, 0);
    assert_eq!(state.items.len(), 5);
    Ok(())
}

#[test]
fn missing_blob_does_not_wedge_subscription_backfill() -> Result<()> {
    let mut env = Env::new("me@example.org")?;
    for i in 1..=5 {
        let h = format!("List-Unsubscribe: <https://lists.example/u/{i}>\r\n");
        let (s, a) = (format!("M{i}"), format!("m{i}@lists.example"));
        env.seed_in(
            env.email,
            env.inbox,
            &format!("m{i}"),
            false,
            100 + i,
            (&s, &a),
            &h,
            false,
        )?;
    }
    // Reset backfill cursor & index and remove the 2nd message's blob file on disk.
    let conn = rusqlite::Connection::open(env.dir.path().join("archive.sqlite3"))?;
    conn.execute_batch("DELETE FROM message_unsubscribe; DELETE FROM subscription_backfill;")?;
    drop(conn);
    env.archive = Archive::open(env.dir.path())?;
    let work = env.archive.subscription_backfill_work(10)?;
    assert_eq!(work.len(), 5);
    let broken_blob = &work[1].blob;
    let blob_path = env
        .dir
        .path()
        .join("messages")
        .join(&broken_blob[..2])
        .join(format!("{broken_blob}.eml"));
    assert!(
        blob_path.exists(),
        "expected blob file at {}",
        blob_path.display()
    );
    std::fs::remove_file(&blob_path)?;

    let processed = backfill_step(&mut env.archive, &env.blobs, 10)?;
    assert_eq!(processed, 5, "all 5 messages should advance the cursor");
    assert_eq!(env.archive.subscription_backfill_remaining()?, 0);
    let items = env.archive.subscriptions(&SubscriptionQuery {
        filter: SubscriptionFilter::All,
        ..Default::default()
    })?;
    assert_eq!(items.len(), 4, "the 4 intact blobs must still be indexed");
    Ok(())
}

#[test]
fn multi_account_auto_archive_and_one_click_unsubscribe_partial_failure() -> Result<()> {
    let mut env = Env::new("work@example.org")?;
    let work = "work@example.org";
    let personal = "personal@example.org";
    let work_arch = env.archive.mailbox(work, "Archive")?;
    let personal_inbox = env.archive.mailbox(personal, "INBOX")?;
    let personal_arch = env.archive.mailbox(personal, "Archive")?;
    env.archive
        .mailbox_server_role(work_arch, Some(MailboxRole::Archive))?;
    env.archive
        .mailbox_server_role(personal_inbox, Some(MailboxRole::Inbox))?;
    env.archive
        .mailbox_server_role(personal_arch, Some(MailboxRole::Archive))?;

    let mut work_acc = Account::fastmail(work)?;
    work_acc.read_only = false;
    work_acc.save(env.dir.path())?;
    let mut personal_acc = Account::fastmail(personal)?;
    personal_acc.read_only = true; // Initially read-only to test refusal!
    personal_acc.save(env.dir.path())?;

    let shared = ("Daily", "daily@shared.example");
    env.seed_in(
        work,
        env.inbox,
        "w1",
        false,
        100,
        shared,
        "List-Unsubscribe: <https://unsub.work.example/tok-w>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
        true,
    )?;
    env.seed_in(
        personal,
        personal_inbox,
        "p1",
        false,
        200,
        shared,
        "List-Unsubscribe: <https://unsub.personal.example/tok-p>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
        true,
    )?;

    let mut state = SubscriptionsState::default();
    state.refresh(&env.archive)?;
    assert_eq!(state.items.len(), 1);
    assert_eq!(state.items[0].account_count, 2);

    // 1. Multi-account auto-archive creates rules in BOTH accounts, and restore disables BOTH.
    let auto = state.auto_archive_future(&mut env.archive, &[shared.1.into()], false)?;
    assert_eq!(auto.rules_linked, 2);
    let linked = env.archive.subscription_rule_ids(shared.1)?;
    assert_eq!(linked.len(), 2);
    let rules = env.archive.keyword_rules()?;
    assert_eq!(rules.len(), 2);
    assert!(rules.iter().all(|r| r.enabled));

    state.restore(&mut env.archive, &[shared.1.into()])?;
    let rules = env.archive.keyword_rules()?;
    assert_eq!(rules.len(), 2);
    assert!(rules.iter().all(|r| !r.enabled));

    // 2. Multi-account one-click confirmation includes BOTH distinct hosts and accounts.
    let pending = state
        .prepare_confirmation(&env.archive, &[shared.1.into()], false)?
        .clone();
    assert_eq!(
        pending.hosts,
        vec![
            "unsub.personal.example".to_owned(),
            "unsub.work.example".to_owned()
        ]
    );
    assert_eq!(pending.one_click.len(), 2);

    // If ANY targeted account is read-only, refuse BEFORE firing any POST.
    let calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let c = Arc::clone(&calls);
    assert!(
        state
            .confirm_one_click_with(
                env.dir.path(),
                &pending.hosts,
                false,
                Arc::new(|| {}),
                move |_, url| {
                    c.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(url.to_owned());
                    Ok(200)
                }
            )
            .is_err()
    );
    assert!(
        calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    );

    // 3. Make personal writable, simulate partial failure (work 200, personal fails).
    personal_acc.read_only = false;
    personal_acc.save(env.dir.path())?;
    let c = Arc::clone(&calls);
    state.confirm_one_click_with(
        env.dir.path(),
        &pending.hosts,
        false,
        Arc::new(|| {}),
        move |_, url| {
            c.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(url.to_owned());
            if url.contains("personal") {
                bail!("HTTP 500 from personal host");
            }
            Ok(200)
        },
    )?;
    wait_one_click(&mut state, &mut env.archive)?;
    assert_eq!(
        calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len(),
        2
    );
    assert_eq!(state.outcomes.len(), 2);
    assert!(state.outcomes.iter().any(|o| o.account == work && o.ok));
    assert!(
        state
            .outcomes
            .iter()
            .any(|o| o.account == personal && !o.ok)
    );
    assert!(
        env.archive
            .subscription_by_key(shared.1)?
            .context("shared summary")?
            .status
            .is_none(),
        "partial multi-account failure must NOT mark sender_key unsubscribed"
    );
    assert!(
        state.status.to_ascii_lowercase().contains("partial"),
        "expected partial-failure status, got: {}",
        state.status
    );

    // 4. Retry when both accounts succeed -> marks sender_key unsubscribed.
    let pending2 = state
        .prepare_confirmation(&env.archive, &[shared.1.into()], false)?
        .clone();
    state.confirm_one_click_with(
        env.dir.path(),
        &pending2.hosts,
        false,
        Arc::new(|| {}),
        |_, _| Ok(200),
    )?;
    wait_one_click(&mut state, &mut env.archive)?;
    assert_eq!(
        env.archive
            .subscription_by_key(shared.1)?
            .context("shared summary")?
            .status
            .as_deref(),
        Some("unsubscribed")
    );
    Ok(())
}
