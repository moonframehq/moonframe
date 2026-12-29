use {
    moonmail_core::MailboxRole,
    moonmail_store::{
        Archive, Error, FileBlobs, IncomingMessage, Result,
        subscriptions::{
            MailtoUnsubscribe, SenderKind, SubscriptionFilter, SubscriptionQuery, SubscriptionSort,
            SubscriptionSummary, UnsubscribeMethod, extract_subscription,
        },
    },
};

struct Fix {
    _dir: tempfile::TempDir,
    blobs: FileBlobs,
    archive: Archive,
}

impl Fix {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let archive = Archive::open(dir.path())?;
        Ok(Self {
            _dir: dir,
            blobs,
            archive,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        account: &str,
        mb: i64,
        origin: &str,
        seen: bool,
        ts: i64,
        from: (&str, &str),
        hdrs: &str,
    ) -> Result<()> {
        let raw = format!(
            "From: {} <{}>\r\nTo: {account}\r\nSubject: {origin}\r\nMessage-ID: <{origin}@x>\r\n{hdrs}\r\nBody",
            from.0, from.1
        );
        let id = self
            .archive
            .ingest(
                &moonmail_mime::StalwartParser::default(),
                &self.blobs,
                IncomingMessage {
                    account,
                    mailbox: mb,
                    origin,
                    epoch: 0,
                    uid: None,
                    seen,
                    starred: false,
                    received_at: ts,
                    raw: raw.as_bytes(),
                },
            )
            .map_err(|_| Error::Invalid("ingest failed"))?;
        let sub = extract_subscription(raw.as_bytes(), from.0, from.1)
            .ok_or(Error::Invalid("missing subscription"))?;
        self.archive.record_message_subscription(id, &sub)?;
        Ok(())
    }

    fn q(
        &self,
        filter: SubscriptionFilter,
        sort: SubscriptionSort,
    ) -> Result<Vec<SubscriptionSummary>> {
        self.archive.subscriptions(&SubscriptionQuery {
            filter,
            sort,
            limit: 50,
        })
    }
}

#[test]
fn rfc8058_one_click_and_header_unfolding() -> Result<()> {
    let raw = concat!(
        "From: Daily Digest <news@Example.ORG>\r\nList-Id: \"Daily Digest\"\r\n <digest.lists.example.org>\r\n",
        "List-Unsubscribe: <mailto:leave@lists.example.org?subject=Remove%20me&body=please>,\r\n <https://lists.example.org/u/abc?x=1#frag>\r\n",
        "List-Unsubscribe-Post:\r\n List-Unsubscribe=One-Click\r\nSubject: Hi\r\n\r\nList-Unsubscribe: <https://body.example.org/ignored>\r\n",
    );
    let sub = extract_subscription(raw.as_bytes(), "Daily Digest", "news@Example.ORG")
        .ok_or(Error::Invalid("expected daily digest"))?;
    assert_eq!(sub.sender_kind, SenderKind::List);
    assert_eq!(sub.sender_key, "digest.lists.example.org");
    assert_eq!(sub.display_name, "Daily Digest");
    assert_eq!(sub.method, UnsubscribeMethod::OneClick);
    assert_eq!(
        sub.one_click_url.as_deref(),
        Some("https://lists.example.org/u/abc?x=1")
    );
    assert_eq!(sub.one_click_host.as_deref(), Some("lists.example.org"));
    assert_eq!(
        sub.mailto,
        Some(MailtoUnsubscribe {
            to: "leave@lists.example.org".into(),
            subject: "Remove me".into(),
            body: "please".into(),
        })
    );

    let promo = extract_subscription(
        b"From: Promo <promo@Shop.Example.COM>\r\nList-Unsubscribe: <https://shop.example.com/u>\r\n\r\nSale",
        "Promo",
        "promo@Shop.Example.COM",
    )
    .ok_or(Error::Invalid("expected promo"))?;
    assert_eq!(
        (promo.sender_kind, promo.sender_key.as_str(), promo.method),
        (
            SenderKind::Sender,
            "promo@shop.example.com",
            UnsubscribeMethod::Web
        )
    );
    assert!(
        extract_subscription(
            b"From: a@example.org\r\nSubject: x\r\n\r\nList-Unsubscribe: <https://lists.example.org/u>\r\n",
            "A",
            "a@example.org",
        )
        .is_none()
    );
    Ok(())
}

#[test]
fn ssrf_private_hosts_ports_userinfo_and_oversized_headers_are_rejected() -> Result<()> {
    let targets = "<http://lists.example.org/u> <https://127.0.0.1/u> <https://10.0.0.1/u> \
        <https://172.16.0.1/u> <https://192.168.1.1/u> <https://169.254.169.254/meta> \
        <https://100.64.0.1/u> <https://2130706433/u> <https://0x7f000001/u> \
        <https://0177.0.0.1/u> <https://127.1/u> <https://[::1]/u> \
        <https://[::ffff:127.0.0.1]/u> <https://[fc00::1]/u> <https://[fe80::1]/u> \
        <https://intranet/u> <https://localhost/u> <https://foo.localhost/u> \
        <https://printer.local/u> <https://lists.example.org:8443/u> \
        <https://user:pw@lists.example.org/u> <javascript:alert(1)> <file:///etc/passwd>";
    for bad in targets.split_whitespace() {
        let raw = format!(
            "From: x@example.org\r\nList-Id: <t.example.org>\r\nList-Unsubscribe: {bad}\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n\r\n"
        );
        let sub = extract_subscription(raw.as_bytes(), "X", "x@example.org")
            .ok_or(Error::Invalid("expected list entry"))?;
        assert!(sub.one_click_url.is_none(), "{bad}");
    }
    assert!(
        extract_subscription(
            b"From: x@example.org\r\nList-Unsubscribe: <mailto:a@example.org%0d%0aBcc:%20evil@example.org>\r\n\r\n",
            "X",
            "x@example.org",
        )
        .is_none()
    );
    let huge = format!(
        "From: x@example.org\r\nList-Unsubscribe: <https://lists.example.org/{}>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n\r\n",
        "a".repeat(4100)
    );
    assert!(extract_subscription(huge.as_bytes(), "X", "x@example.org").is_none());
    Ok(())
}

#[test]
fn read_rate_scoring_rarely_read_junk_exclusion_and_filters() -> Result<()> {
    use {SubscriptionFilter as F, SubscriptionSort as S};
    let mut f = Fix::new()?;
    let acc = "me@example.com";
    let (inbox, arch, junk) = (
        f.archive.mailbox(acc, "INBOX")?,
        f.archive.mailbox(acc, "Archive")?,
        f.archive.mailbox(acc, "Junk")?,
    );
    for (mb, role) in [
        (inbox, MailboxRole::Inbox),
        (arch, MailboxRole::Archive),
        (junk, MailboxRole::Junk),
    ] {
        f.archive.mailbox_server_role(mb, Some(role))?;
    }
    let noise = ("Noise", "noise@marketing.example");
    let good = ("Good", "good@news.example");
    let spam = ("Spam", "spam@bad.example");
    let fresh = ("New", "new@fresh.example");
    for i in 1..=10 {
        let h = format!(
            "List-Unsubscribe: <https://marketing.example/u/{i}>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n"
        );
        f.push(acc, inbox, &format!("n{i}"), i == 1, 1000 + i, noise, &h)?;
    }
    for i in 1..=4 {
        let h = format!(
            "List-Id: Good <good.news.example>\r\nList-Unsubscribe: <https://news.example/u/{i}>\r\n"
        );
        f.push(acc, arch, &format!("g{i}"), i <= 3, 2000 + i, good, &h)?;
    }
    f.push(
        acc,
        junk,
        "s1",
        false,
        3000,
        spam,
        "List-Unsubscribe: <https://bad.example/u>\r\n",
    )?;
    for i in 1..=2 {
        let h = "List-Unsubscribe: <mailto:leave@fresh.example>\r\n";
        f.push(acc, inbox, &format!("f{i}"), false, 4000 + i, fresh, h)?;
    }

    let all = f.q(F::All, S::Volume)?;
    assert_eq!(all.len(), 3);
    let top = &all[0];
    assert_eq!(
        (
            top.sender_key.as_str(),
            top.total,
            top.read_rate_pct,
            top.rarely_read
        ),
        (noise.1, 10, 10, true)
    );
    assert_eq!(
        top.one_click_url.as_deref(),
        Some("https://marketing.example/u/10")
    );
    assert_eq!(f.q(F::RarelyRead, S::LowestReadRate)?.len(), 1);
    let recent = f.q(F::Unhandled, S::MostRecent)?;
    assert_eq!(
        (recent[0].sender_key.as_str(), recent[0].rarely_read),
        (fresh.1, false)
    );

    f.archive
        .set_subscription_status("good.news.example", Some("approved"), None)?;
    f.archive
        .set_subscription_status(noise.1, Some("unsubscribed"), None)?;
    assert_eq!(f.q(F::Approved, S::Volume)?.len(), 1);
    assert_eq!(f.q(F::Unsubscribed, S::Volume)?.len(), 1);
    assert_eq!(f.q(F::RarelyRead, S::Volume)?.len(), 0);
    assert_eq!(
        f.archive.subscription_message_ids(noise.1, true, 50)?.len(),
        10
    );
    assert_eq!(
        f.archive
            .subscription_message_ids("good.news.example", true, 50)?
            .len(),
        0
    );
    assert_eq!(
        f.archive
            .subscription_message_ids("good.news.example", false, 50)?
            .len(),
        4
    );
    Ok(())
}

#[test]
fn account_scoped_subscriptions_and_lookup_isolate_accounts() -> Result<()> {
    let mut f = Fix::new()?;
    let (inbox_a, inbox_b) = (
        f.archive.mailbox("a@example.com", "INBOX")?,
        f.archive.mailbox("b@example.com", "INBOX")?,
    );
    f.archive
        .mailbox_server_role(inbox_a, Some(MailboxRole::Inbox))?;
    f.archive
        .mailbox_server_role(inbox_b, Some(MailboxRole::Inbox))?;

    let shared = ("Shared", "shared@news.example");
    let only_b = ("Secret", "secret@onlyb.example");
    let hdr = "List-Unsubscribe: <https://news.example/u>\r\n";
    f.push("a@example.com", inbox_a, "sa1", true, 100, shared, hdr)?;
    f.push("b@example.com", inbox_b, "sb1", false, 200, shared, hdr)?;
    f.push("b@example.com", inbox_b, "sb2", false, 201, shared, hdr)?;
    f.push("b@example.com", inbox_b, "ob1", false, 300, only_b, hdr)?;

    let q = SubscriptionQuery {
        filter: SubscriptionFilter::All,
        sort: SubscriptionSort::Volume,
        limit: 50,
    };
    let for_a = f
        .archive
        .subscriptions_for_accounts(&q, &["a@example.com".into()])?;
    assert_eq!(for_a.len(), 1);
    assert_eq!(for_a[0].sender_key, shared.1);
    assert_eq!(for_a[0].total, 1);
    assert_eq!(for_a[0].read_rate_pct, 100);
    assert_eq!(for_a[0].latest_account, "a@example.com");

    assert!(f.archive.subscriptions_for_accounts(&q, &[])?.is_empty());
    assert_eq!(
        f.archive.subscription_accounts(shared.1)?,
        vec!["a@example.com".to_owned(), "b@example.com".to_owned()]
    );
    assert_eq!(
        f.archive.subscription_accounts(only_b.1)?,
        vec!["b@example.com".to_owned()]
    );
    assert_eq!(
        f.archive
            .subscription_by_key(shared.1)?
            .ok_or(Error::Invalid("expected shared summary"))?
            .total,
        3
    );
    assert!(f.archive.subscription_by_key("missing@example")?.is_none());
    Ok(())
}

#[test]
fn multi_account_archive_rules_restore_and_one_click_targets() -> Result<()> {
    let mut f = Fix::new()?;
    let (work, personal) = ("work@example.com", "personal@example.com");
    let (in_w, arch_w) = (
        f.archive.mailbox(work, "INBOX")?,
        f.archive.mailbox(work, "Archive")?,
    );
    let (in_p, arch_p) = (
        f.archive.mailbox(personal, "INBOX")?,
        f.archive.mailbox(personal, "Archive")?,
    );
    for (mb, role) in [
        (in_w, MailboxRole::Inbox),
        (arch_w, MailboxRole::Archive),
        (in_p, MailboxRole::Inbox),
        (arch_p, MailboxRole::Archive),
    ] {
        f.archive.mailbox_server_role(mb, Some(role))?;
    }

    let shared = ("Digest", "digest@shared.example");
    f.push(
        work,
        in_w,
        "w1",
        false,
        100,
        shared,
        "List-Unsubscribe: <https://unsub.work.example/old>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
    )?;
    f.push(
        work,
        in_w,
        "w2",
        false,
        150,
        shared,
        "List-Unsubscribe: <https://unsub.work.example/new>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
    )?;
    f.push(
        personal,
        in_p,
        "p1",
        false,
        200,
        shared,
        "List-Unsubscribe: <https://unsub.personal.example/tok>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
    )?;

    // Latest one-click target returned per account.
    let targets = f.archive.subscription_one_click_targets(shared.1)?;
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0].account, personal);
    assert_eq!(
        targets[0].one_click_url,
        "https://unsub.personal.example/tok"
    );
    assert_eq!(targets[0].one_click_host, "unsub.personal.example");
    assert_eq!(targets[1].account, work);
    assert_eq!(targets[1].one_click_url, "https://unsub.work.example/new");
    assert_eq!(targets[1].one_click_host, "unsub.work.example");

    // Multi-account auto-archive creates rules for BOTH accounts.
    let summary = f
        .archive
        .subscription_by_key(shared.1)?
        .ok_or(Error::Invalid("expected summary"))?;
    let linked = f.archive.ensure_subscription_archive_rules(&summary)?;
    assert_eq!(linked.len(), 2);
    assert_eq!(f.archive.subscription_rule_ids(shared.1)?.len(), 2);
    let primary = linked[0].1;
    f.archive
        .set_subscription_status(shared.1, Some("auto_archived"), Some(primary))?;
    assert!(f.archive.keyword_rules()?.iter().all(|r| r.enabled));

    // Restore atomically disables ALL linked rules and clears state + subscription_rules.
    let disabled = f.archive.restore_subscription(shared.1)?;
    assert_eq!(disabled, 2);
    assert!(f.archive.keyword_rules()?.iter().all(|r| !r.enabled));
    assert!(f.archive.subscription_rule_ids(shared.1)?.is_empty());
    assert!(
        f.archive
            .subscription_by_key(shared.1)?
            .ok_or(Error::Invalid("expected summary"))?
            .status
            .is_none()
    );
    Ok(())
}
