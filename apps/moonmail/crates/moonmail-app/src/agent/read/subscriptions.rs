//! Read tool for Bulk Unsubscriber with Read-Rate Scoring.

use {
    super::*,
    moonmail_store::subscriptions::{
        SubscriptionFilter, SubscriptionQuery, SubscriptionSort, SubscriptionSummary,
    },
};

pub(super) fn subscriptions(call: Call<'_>) -> Result<Value> {
    let Call {
        root,
        access,
        args,
        archive,
    } = call;
    access.require_any(Capability::Read)?;
    let filter = parse_filter(args.text("filter").unwrap_or("unhandled").trim())?;
    let sort = parse_sort(args.text("sort").unwrap_or("volume").trim())?;
    let limit = args.limit(100, 1000)?;

    let query = SubscriptionQuery {
        filter: SubscriptionFilter::All,
        sort,
        limit: 1000,
    };
    let all = match access.allowed_accounts(root, &archive, Capability::Read)? {
        Some(accounts) => archive.subscriptions_for_accounts(&query, &accounts)?,
        None => archive.subscriptions(&query)?,
    };
    let rarely_read_count = all.iter().filter(|item| item.rarely_read).count();
    let mut matching: Vec<_> = all
        .into_iter()
        .filter(|item| matches_filter(item, filter))
        .collect();
    let total = matching.len();
    matching.truncate(limit);
    let items: Vec<Value> = matching.iter().map(serialize_item).collect();
    Ok(json!({
        "total": total,
        "rarely_read_count": rarely_read_count,
        "items": items,
    }))
}

fn parse_filter(raw: &str) -> Result<SubscriptionFilter> {
    match raw {
        "unhandled" => Ok(SubscriptionFilter::Unhandled),
        "rarely_read" => Ok(SubscriptionFilter::RarelyRead),
        "all" => Ok(SubscriptionFilter::All),
        "approved" => Ok(SubscriptionFilter::Approved),
        "unsubscribed" => Ok(SubscriptionFilter::Unsubscribed),
        "done" => Ok(SubscriptionFilter::Done),
        other => bail!(
            "Invalid `filter` `{other}`; expected `unhandled`, `rarely_read`, `all`, `approved`, `unsubscribed`, or `done`"
        ),
    }
}

fn parse_sort(raw: &str) -> Result<SubscriptionSort> {
    match raw {
        "volume" => Ok(SubscriptionSort::Volume),
        "lowest_read_rate" => Ok(SubscriptionSort::LowestReadRate),
        "most_recent" => Ok(SubscriptionSort::MostRecent),
        other => bail!(
            "Invalid `sort` `{other}`; expected `volume`, `lowest_read_rate`, or `most_recent`"
        ),
    }
}

fn matches_filter(item: &SubscriptionSummary, filter: SubscriptionFilter) -> bool {
    match filter {
        SubscriptionFilter::Unhandled => item.status.is_none(),
        SubscriptionFilter::RarelyRead => item.rarely_read,
        SubscriptionFilter::All => true,
        SubscriptionFilter::Approved => item.status.as_deref() == Some("approved"),
        SubscriptionFilter::Unsubscribed => item.status.as_deref() == Some("unsubscribed"),
        SubscriptionFilter::Done => item.status.is_some(),
    }
}

fn available_methods(item: &SubscriptionSummary) -> Vec<&'static str> {
    let mut methods = Vec::new();
    if item.one_click_url.is_some() {
        methods.push("one_click");
    }
    if item.web_url.is_some() {
        methods.push("web");
    }
    if item.mailto.is_some() {
        methods.push("mailto");
    }
    if methods.is_empty() {
        methods.push("none");
    }
    methods
}

fn serialize_item(item: &SubscriptionSummary) -> Value {
    // Intentionally omit `one_click_url`: one-click HTTP POST targets stay
    // strictly user-confirmed in the UI and are never exposed to agents.
    json!({
        "sender_key": item.sender_key,
        "sender_kind": item.sender_kind,
        "display_name": item.display_name,
        "account_count": item.account_count,
        "total": item.total,
        "read_count": item.read_count,
        "unread_count": item.unread_count,
        "inbox_count": item.inbox_count,
        "read_rate_pct": item.read_rate_pct,
        "rarely_read": item.rarely_read,
        "last_received": item.last_received,
        "method": item.method,
        "available_methods": available_methods(item),
        "one_click_host": item.one_click_host,
        "status": item.status,
        "rule_id": item.rule_id,
        "latest_message_id": item.latest_message_id,
        "latest_account": item.latest_account,
    })
}

#[cfg(test)]
mod tests {
    use {
        crate::agent::{access::AgentAuth, tools},
        anyhow::{Context, Result},
        moonmail_core::MailboxRole,
        moonmail_store::{
            AgentPreset, Archive, FileBlobs, IncomingMessage, subscriptions::extract_subscription,
        },
        secrecy::SecretString,
        serde_json::{Value, json},
        std::path::Path,
    };

    fn seed(
        archive: &mut Archive,
        blobs: &FileBlobs,
        account: &str,
        mailbox: i64,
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
        let id = archive.ingest(
            &moonmail_mime::StalwartParser::default(),
            blobs,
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
        let sub = extract_subscription(raw.as_bytes(), from.0, from.1)
            .context("expected subscription metadata")?;
        archive.record_message_subscription(id, &sub)?;
        Ok(())
    }

    fn call_as(root: &Path, key: &SecretString, args: Value) -> Result<Value> {
        tools::call_with_auth(
            root,
            "mcp",
            &AgentAuth::Key(key.clone()),
            "subscriptions",
            args.as_object().context("args")?,
        )
    }

    #[test]
    fn subscriptions_read_rate_methods_filters_sorts_and_hides_one_click_url() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let mut archive = Archive::open(dir.path())?;
        let acc = "me@example.org";
        let inbox = archive.mailbox(acc, "INBOX")?;
        archive.mailbox_server_role(inbox, Some(MailboxRole::Inbox))?;

        for i in 1..=10 {
            let hdrs = concat!(
                "List-Unsubscribe: <mailto:leave@promo.example>, <https://unsub.promo.example/token-secret>\r\n",
                "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            );
            seed(
                &mut archive,
                &blobs,
                acc,
                inbox,
                &format!("p{i}"),
                i == 1,
                1000 + i,
                ("Promo", "promo@promo.example"),
                hdrs,
            )?;
        }
        for i in 1..=4 {
            seed(
                &mut archive,
                &blobs,
                acc,
                inbox,
                &format!("w{i}"),
                i <= 3,
                2000 + i,
                ("Blog", "news@blog.example"),
                "List-Unsubscribe: <https://blog.example/unsub>\r\n",
            )?;
        }
        for i in 1..=2 {
            seed(
                &mut archive,
                &blobs,
                acc,
                inbox,
                &format!("m{i}"),
                false,
                3000 + i,
                ("Club", "club@club.example"),
                "List-Unsubscribe: <mailto:leave@club.example>\r\n",
            )?;
        }
        seed(
            &mut archive,
            &blobs,
            acc,
            inbox,
            "l1",
            true,
            4000,
            ("Dev", "dev@lists.example"),
            "List-Id: Dev <dev.lists.example>\r\n",
        )?;
        drop(archive);

        let res = tools::call(
            dir.path(),
            "cli",
            "subscriptions",
            json!({}).as_object().context("args")?,
        )?;
        assert_eq!(res["total"], 4);
        assert_eq!(res["rarely_read_count"], 1);
        let items = res["items"].as_array().context("items")?;
        assert_eq!(items.len(), 4);

        // Volume sort puts Promo (10 msgs, 10% read rate, one_click) first.
        let promo = &items[0];
        assert_eq!(promo["sender_key"], "promo@promo.example");
        assert_eq!(promo["read_rate_pct"], 10);
        assert_eq!(promo["rarely_read"], true);
        assert_eq!(promo["method"], "one_click");
        assert_eq!(
            promo["available_methods"],
            json!(["one_click", "web", "mailto"])
        );
        assert_eq!(promo["one_click_host"], "unsub.promo.example");
        assert!(
            promo.get("one_click_url").is_none(),
            "secret one-click token URL must never be exposed to agents"
        );

        let blog = items
            .iter()
            .find(|i| i["sender_key"] == "news@blog.example")
            .context("blog")?;
        assert_eq!(blog["read_rate_pct"], 75);
        assert_eq!(blog["method"], "web");
        assert_eq!(blog["available_methods"], json!(["web"]));

        let club = items
            .iter()
            .find(|i| i["sender_key"] == "club@club.example")
            .context("club")?;
        assert_eq!(club["method"], "mailto");
        assert_eq!(club["available_methods"], json!(["mailto"]));

        let dev = items
            .iter()
            .find(|i| i["sender_key"] == "dev.lists.example")
            .context("dev")?;
        assert_eq!(dev["method"], "none");
        assert_eq!(dev["available_methods"], json!(["none"]));

        // Filter & sort & limit checks.
        let rarely = tools::call(
            dir.path(),
            "cli",
            "subscriptions",
            json!({"filter": "rarely_read", "sort": "lowest_read_rate"})
                .as_object()
                .context("args")?,
        )?;
        assert_eq!(rarely["total"], 1);
        assert_eq!(rarely["items"][0]["sender_key"], "promo@promo.example");

        let capped = tools::call(
            dir.path(),
            "cli",
            "subscriptions",
            json!({"sort": "most_recent", "limit": 2})
                .as_object()
                .context("args")?,
        )?;
        assert_eq!(capped["total"], 4);
        assert_eq!(capped["items"].as_array().context("items")?.len(), 2);
        assert_eq!(capped["items"][0]["sender_key"], "dev.lists.example");

        // Invalid filter / sort return errors.
        assert!(
            tools::call(
                dir.path(),
                "cli",
                "subscriptions",
                json!({"filter": "bogus"}).as_object().context("args")?,
            )
            .is_err()
        );
        assert!(
            tools::call(
                dir.path(),
                "cli",
                "subscriptions",
                json!({"sort": "bogus"}).as_object().context("args")?,
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn subscriptions_enforces_per_account_read_access() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let mut archive = Archive::open(dir.path())?;
        let inbox_a = archive.mailbox("a@example.org", "INBOX")?;
        let inbox_b = archive.mailbox("b@example.org", "INBOX")?;
        archive.mailbox_server_role(inbox_a, Some(MailboxRole::Inbox))?;
        archive.mailbox_server_role(inbox_b, Some(MailboxRole::Inbox))?;

        let shared = ("Shared", "shared@news.example");
        let only_a = ("OnlyA", "onlya@news.example");
        let only_b = ("OnlyB", "onlyb@news.example");
        let hdr = "List-Unsubscribe: <https://news.example/u>\r\n";

        // Account A: shared (2 read -> 100%), only_a (4 unread -> 0%, rarely_read).
        for i in 1..=2 {
            seed(
                &mut archive,
                &blobs,
                "a@example.org",
                inbox_a,
                &format!("sa{i}"),
                true,
                100 + i,
                shared,
                hdr,
            )?;
        }
        for i in 1..=4 {
            seed(
                &mut archive,
                &blobs,
                "a@example.org",
                inbox_a,
                &format!("oa{i}"),
                false,
                200 + i,
                only_a,
                hdr,
            )?;
        }
        // Account B: shared (5 unread), only_b (5 unread -> rarely_read on B only).
        for i in 1..=5 {
            seed(
                &mut archive,
                &blobs,
                "b@example.org",
                inbox_b,
                &format!("sb{i}"),
                false,
                300 + i,
                shared,
                hdr,
            )?;
            seed(
                &mut archive,
                &blobs,
                "b@example.org",
                inbox_b,
                &format!("ob{i}"),
                false,
                400 + i,
                only_b,
                hdr,
            )?;
        }

        let (_, key_a) = archive.create_agent(
            "ReaderA",
            AgentPreset::ReadOnly,
            &["a@example.org".to_owned()],
        )?;
        let (_, key_none) = archive.create_agent("NoRead", AgentPreset::ReadOnly, &[])?;
        drop(archive);

        // Restricted agent on A only sees A's subscriptions and A's read-rate/counts.
        let res = call_as(dir.path(), &key_a, json!({"filter": "all"}))?;
        assert_eq!(res["total"], 2);
        assert_eq!(res["rarely_read_count"], 1);
        let items = res["items"].as_array().context("items")?;
        assert!(items.iter().all(|i| i["sender_key"] != only_b.1));
        let shared_item = items
            .iter()
            .find(|i| i["sender_key"] == shared.1)
            .context("shared")?;
        assert_eq!(shared_item["total"], 2);
        assert_eq!(shared_item["read_rate_pct"], 100);
        assert_eq!(shared_item["rarely_read"], false);
        assert_eq!(shared_item["latest_account"], "a@example.org");

        // Agent with no Read grant is denied.
        assert!(call_as(dir.path(), &key_none, json!({})).is_err());
        Ok(())
    }
}
