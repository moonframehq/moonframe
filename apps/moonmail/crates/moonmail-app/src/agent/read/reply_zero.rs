//! Reading Reply Zero lists, counts, and overdue thresholds.

use {
    super::*,
    moonmail_store::reply_zero::{ReplyState, ReplyThreadItem, ReplyZeroCounts},
};

const FILTER_FETCH_LIMIT: usize = 10_000;

pub(super) fn reply_zero(call: Call<'_>) -> Result<Value> {
    let Call {
        access,
        args,
        mut archive,
        ..
    } = call;
    access.require_any(Capability::Read)?;
    let tab = args.text("tab").unwrap_or("all").trim();
    if !matches!(tab, "to_reply" | "awaiting_reply" | "all") {
        bail!("Invalid `tab` `{tab}`; expected `to_reply`, `awaiting_reply`, or `all`");
    }
    let overdue_only = args.boolean("overdue_only")?.unwrap_or(false);
    let limit = args.limit(50, 200)?;
    if archive.reply_zero_needs_backfill()? {
        archive.rebuild_reply_threads_limit(1_000)?;
    } else {
        archive.reply_zero_sync_dirty()?;
    }
    let now = chrono::Utc::now().timestamp();
    let settings = archive.reply_zero_settings()?;

    let (counts, mut items) = if access.agent().is_none() {
        let counts = archive.reply_zero_counts(now)?;
        let items = match tab {
            "to_reply" => archive.reply_zero_list(ReplyState::ToReply, now, limit)?,
            "awaiting_reply" => archive.reply_zero_list(ReplyState::AwaitingReply, now, limit)?,
            "all" => merge_sorted(
                archive.reply_zero_list(ReplyState::ToReply, now, limit)?,
                archive.reply_zero_list(ReplyState::AwaitingReply, now, limit)?,
            ),
            _ => unreachable!(),
        };
        (counts, items)
    } else {
        let mut to_reply = archive.reply_zero_list(ReplyState::ToReply, now, FILTER_FETCH_LIMIT)?;
        to_reply.retain(|item| access.allows(&item.account, Capability::Read));
        let mut awaiting =
            archive.reply_zero_list(ReplyState::AwaitingReply, now, FILTER_FETCH_LIMIT)?;
        awaiting.retain(|item| access.allows(&item.account, Capability::Read));
        let counts = ReplyZeroCounts {
            to_reply: to_reply.len() as u64,
            to_reply_overdue: to_reply.iter().filter(|item| item.overdue).count() as u64,
            awaiting_reply: awaiting.len() as u64,
            awaiting_overdue: awaiting.iter().filter(|item| item.overdue).count() as u64,
        };
        let items = match tab {
            "to_reply" => to_reply,
            "awaiting_reply" => awaiting,
            "all" => merge_sorted(to_reply, awaiting),
            _ => unreachable!(),
        };
        (counts, items)
    };

    if overdue_only {
        items.retain(|item| item.overdue);
    }
    items.truncate(limit);

    Ok(json!({
        "counts": counts,
        "settings": settings,
        "items": items,
    }))
}

fn merge_sorted(
    mut to_reply: Vec<ReplyThreadItem>,
    awaiting: Vec<ReplyThreadItem>,
) -> Vec<ReplyThreadItem> {
    to_reply.extend(awaiting);
    to_reply.sort_by(|a, b| {
        b.overdue
            .cmp(&a.overdue)
            .then_with(|| {
                if a.overdue {
                    a.last_at.cmp(&b.last_at)
                } else {
                    b.last_at.cmp(&a.last_at)
                }
            })
            .then_with(|| b.message_id.0.cmp(&a.message_id.0))
    });
    to_reply
}

#[cfg(test)]
mod tests {
    use {
        crate::agent::{
            access::{AccessContext, AgentAuth},
            tools::{self, visible_tools},
        },
        anyhow::{Context, Result},
        moonmail_core::MailboxRole,
        moonmail_mime::StalwartParser,
        moonmail_store::{AgentPreset, Archive, Capability, FileBlobs, IncomingMessage},
        secrecy::SecretString,
        serde_json::{Value, json},
        std::path::Path,
    };

    fn call_local(root: &Path, args: Value) -> Result<Value> {
        tools::call(root, "mcp", "reply_zero", args.as_object().context("args")?)
    }

    fn call_key(root: &Path, key: &SecretString, args: Value) -> Result<Value> {
        tools::call_with_auth(
            root,
            "mcp",
            &AgentAuth::Key(key.clone()),
            "reply_zero",
            args.as_object().context("args")?,
        )
    }

    fn seed_archive(root: &Path) -> Result<()> {
        let mut archive = Archive::open(root)?;
        let blobs = FileBlobs::new(root);
        let parser = StalwartParser::default();
        let now = chrono::Utc::now().timestamp();
        let old = now - 8 * 86_400;

        let inbox_a = archive.mailbox("a@example.org", "INBOX")?;
        let sent_a = archive.mailbox("a@example.org", "Sent")?;
        archive.mailbox_server_role(sent_a, Some(MailboxRole::Sent))?;
        let inbox_b = archive.mailbox("b@example.org", "INBOX")?;

        archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: "a@example.org",
                mailbox: inbox_a,
                origin: "rz-read-a-old",
                epoch: 1,
                uid: None,
                seen: false,
                starred: false,
                received_at: old,
                raw: b"Message-ID: <a-old@ex>\r\nFrom: Alice <alice@client.org>\r\nTo: a@example.org\r\nSubject: Overdue A\r\n\r\nPlease reply",
            },
        )?;
        archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: "a@example.org",
                mailbox: sent_a,
                origin: "rz-read-a-await",
                epoch: 1,
                uid: None,
                seen: true,
                starred: false,
                received_at: now,
                raw: b"Message-ID: <a-await@ex>\r\nFrom: a@example.org\r\nTo: Bob <bob@partner.org>\r\nSubject: Fresh Awaiting A\r\n\r\nChecking in",
            },
        )?;
        archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: "b@example.org",
                mailbox: inbox_b,
                origin: "rz-read-b-old",
                epoch: 1,
                uid: None,
                seen: false,
                starred: false,
                received_at: old,
                raw: b"Message-ID: <b-old@ex>\r\nFrom: Carol <carol@other.org>\r\nTo: b@example.org\r\nSubject: Secret B\r\n\r\nPrivate",
            },
        )?;
        archive.rebuild_reply_threads()?;
        Ok(())
    }

    #[test]
    fn reply_zero_read_tool_filters_tabs_overdue_and_limit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        seed_archive(dir.path())?;

        let all = call_local(dir.path(), json!({}))?;
        assert_eq!(all["counts"]["to_reply"], 2);
        assert_eq!(all["counts"]["to_reply_overdue"], 2);
        assert_eq!(all["counts"]["awaiting_reply"], 1);
        assert_eq!(all["counts"]["awaiting_overdue"], 0);
        assert_eq!(all["settings"]["to_reply_days"], 3);
        let items = all["items"].as_array().context("items")?;
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["overdue"], true);
        assert_eq!(items[2]["overdue"], false);

        let to_reply = call_local(dir.path(), json!({ "tab": "to_reply" }))?;
        let to_items = to_reply["items"].as_array().context("to_items")?;
        assert_eq!(to_items.len(), 2);
        assert!(to_items.iter().all(|item| item["state"] == "to_reply"));

        let awaiting = call_local(dir.path(), json!({ "tab": "awaiting_reply" }))?;
        let aw_items = awaiting["items"].as_array().context("aw_items")?;
        assert_eq!(aw_items.len(), 1);
        assert_eq!(aw_items[0]["state"], "awaiting_reply");

        let overdue = call_local(dir.path(), json!({ "tab": "all", "overdue_only": true }))?;
        let od_items = overdue["items"].as_array().context("od_items")?;
        assert_eq!(od_items.len(), 2);
        assert!(od_items.iter().all(|item| item["overdue"] == true));

        let limited = call_local(dir.path(), json!({ "limit": 1 }))?;
        assert_eq!(limited["items"].as_array().context("limited")?.len(), 1);

        assert!(call_local(dir.path(), json!({ "tab": "bogus" })).is_err());
        Ok(())
    }

    #[test]
    fn reply_zero_read_tool_enforces_visibility_and_per_account_isolation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        seed_archive(dir.path())?;
        let mut archive = Archive::open(dir.path())?;
        let (_, key_a) = archive.create_agent(
            "ReaderA",
            AgentPreset::ReadOnly,
            &["a@example.org".to_owned()],
        )?;
        let (no_read_agent, key_no_read) =
            archive.create_agent("NoRead", AgentPreset::ReadOnly, &[])?;
        archive.set_agent_account_capability(
            &no_read_agent.id,
            "a@example.org",
            Capability::CalendarRead,
            true,
        )?;
        drop(archive);

        let ctx_a = AccessContext::resolve(dir.path(), &AgentAuth::Key(key_a.clone()))?;
        assert!(visible_tools(&ctx_a).iter().any(|t| t.name == "reply_zero"));

        let ctx_no_read = AccessContext::resolve(dir.path(), &AgentAuth::Key(key_no_read.clone()))?;
        assert!(
            !visible_tools(&ctx_no_read)
                .iter()
                .any(|t| t.name == "reply_zero")
        );
        assert!(call_key(dir.path(), &key_no_read, json!({})).is_err());

        // Agent with Read only on account A sees only A's items AND only A's counts.
        let res_a = call_key(dir.path(), &key_a, json!({ "tab": "all", "limit": 50 }))?;
        assert_eq!(res_a["counts"]["to_reply"], 1);
        assert_eq!(res_a["counts"]["to_reply_overdue"], 1);
        assert_eq!(res_a["counts"]["awaiting_reply"], 1);
        assert_eq!(res_a["counts"]["awaiting_overdue"], 0);
        let items_a = res_a["items"].as_array().context("items_a")?;
        assert_eq!(items_a.len(), 2);
        assert!(
            items_a
                .iter()
                .all(|item| item["account"] == "a@example.org")
        );
        Ok(())
    }

    #[test]
    fn reply_zero_read_tool_backfills_legacy_archive_when_table_empty() -> Result<()> {
        let dir = tempfile::tempdir()?;
        seed_archive(dir.path())?;
        let conn = rusqlite::Connection::open(dir.path().join("archive.sqlite3"))?;
        conn.execute("DELETE FROM reply_threads", [])?;
        drop(conn);

        let res = call_local(dir.path(), json!({ "tab": "all" }))?;
        assert_eq!(res["counts"]["to_reply"], 2);
        assert_eq!(res["counts"]["awaiting_reply"], 1);
        assert_eq!(res["items"].as_array().context("items")?.len(), 3);
        Ok(())
    }
}
