//! Write tool for Bulk Unsubscriber sender dispositions (`approve`, `restore`,
//! `auto_archive`).
//!
//! Safety invariant: MCP/CLI agents NEVER execute RFC 8058 one-click HTTP POST
//! unsubscribe requests. One-click unsubscribe stays strictly user-confirmed in
//! the Moonmail UI with `moonmail_network::WriteAccess`.

use {super::*, std::collections::BTreeSet};

const TRANSFER_BATCH: usize = 100;
const MAX_ARCHIVE_PER_SENDER: usize = 500;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Decision {
    Approve,
    Restore,
    AutoArchive,
}

pub(super) fn decide_subscription(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        root,
        access,
        args,
        mut archive,
        ..
    } = call;
    let sender_key = args.required("sender_key")?.trim().to_owned();
    let decision = parse_decision(args.required("decision")?.trim())?;
    let archive_existing = args.boolean("archive_existing")?.unwrap_or(false);
    if archive_existing && decision != Decision::AutoArchive {
        bail!("`archive_existing` is only valid when `decision` is `auto_archive`");
    }

    access.require_any(Capability::Rules)?;
    if decision == Decision::AutoArchive && archive_existing {
        access.require_any(Capability::Move)?;
    }

    let accounts = archive.subscription_accounts(&sender_key)?;
    let rule_accounts = archive.subscription_rule_accounts(&sender_key)?;
    let affected_accounts: BTreeSet<String> = accounts
        .iter()
        .chain(rule_accounts.iter())
        .cloned()
        .collect();
    match decision {
        Decision::Approve | Decision::Restore => {
            if affected_accounts.is_empty() {
                access.require_all_known(root, &archive, Capability::Rules)?;
            } else {
                for account in &affected_accounts {
                    access.require(account, Capability::Rules)?;
                }
            }
            let disabled_rules = archive.restore_subscription(&sender_key)?;
            let (status, decision_str, summary) = match decision {
                Decision::Approve => {
                    archive.set_subscription_status(&sender_key, Some("approved"), None)?;
                    (
                        Some("approved"),
                        "approve",
                        format!("Approved subscription `{sender_key}`"),
                    )
                },
                Decision::Restore => (
                    None,
                    "restore",
                    if disabled_rules > 0 {
                        format!(
                            "Restored subscription `{sender_key}` and disabled {disabled_rules} auto-archive rule(s)"
                        )
                    } else {
                        format!("Restored subscription `{sender_key}` to unhandled")
                    },
                ),
                Decision::AutoArchive => unreachable!(),
            };
            let account = if affected_accounts.len() == 1 {
                affected_accounts.iter().next().cloned().unwrap_or_default()
            } else {
                String::new()
            };
            Ok(WriteOutcome {
                value: json!({
                    "sender_key": sender_key,
                    "decision": decision_str,
                    "status": status,
                    "disabled_rules": disabled_rules,
                }),
                summary,
                account,
                undo: None,
            })
        },
        Decision::AutoArchive => {
            if accounts.is_empty() {
                bail!("No subscription found for `{sender_key}`");
            }
            // Verify per-account Rules across both live-mail and existing linked-rule
            // accounts (plus Move when archiving existing mail) BEFORE mutating anything.
            for account in &affected_accounts {
                access.require(account, Capability::Rules)?;
            }
            if archive_existing {
                for account in &accounts {
                    access.require(account, Capability::Move)?;
                }
            }
            let item = archive
                .subscription_by_key(&sender_key)?
                .with_context(|| format!("No subscription found for `{sender_key}`"))?;
            access.require(&item.latest_account, Capability::Rules)?;
            if archive_existing {
                access.require(&item.latest_account, Capability::Move)?;
            }
            let existing_ids = if archive_existing {
                let ids = archive.subscription_message_ids(
                    &item.sender_key,
                    true,
                    MAX_ARCHIVE_PER_SENDER,
                )?;
                require_messages(&archive, access, &ids, Capability::Move)?;
                ids
            } else {
                Vec::new()
            };

            let linked = archive.ensure_subscription_archive_rules(&item)?;
            let primary_rule_id = linked
                .iter()
                .find(|(account, _)| account == &item.latest_account)
                .or_else(|| linked.first())
                .map(|(_, id)| *id);
            archive.set_subscription_status(
                &item.sender_key,
                Some("auto_archived"),
                primary_rule_id,
            )?;
            let (messages_queued, skipped) = if archive_existing {
                queue_archive_moves(&mut archive, &existing_ids)
            } else {
                (0, 0)
            };
            let rules_json: Vec<Value> = linked
                .iter()
                .map(|(account, rule_id)| json!({ "account": account, "rule_id": rule_id }))
                .collect();
            let summary = if archive_existing {
                format!(
                    "Auto-archive linked {} rule(s) for `{}` ({messages_queued} existing message(s) queued)",
                    linked.len(),
                    item.sender_key
                )
            } else {
                format!(
                    "Auto-archive linked {} rule(s) for `{}`",
                    linked.len(),
                    item.sender_key
                )
            };
            let account = if accounts.len() == 1 {
                accounts[0].clone()
            } else {
                String::new()
            };
            Ok(WriteOutcome {
                value: json!({
                    "sender_key": item.sender_key,
                    "decision": "auto_archive",
                    "status": "auto_archived",
                    "rule_id": primary_rule_id,
                    "rules": rules_json,
                    "accounts": accounts,
                    "account": item.latest_account,
                    "archive_existing": archive_existing,
                    "messages_queued": messages_queued,
                    "skipped": skipped,
                }),
                summary,
                account,
                undo: None,
            })
        },
    }
}

fn parse_decision(raw: &str) -> Result<Decision> {
    match raw {
        "approve" => Ok(Decision::Approve),
        "restore" => Ok(Decision::Restore),
        "auto_archive" => Ok(Decision::AutoArchive),
        other => bail!(
            "Invalid `decision` `{other}`; expected `approve`, `restore`, or `auto_archive`. One-click HTTP unsubscribe is never available to agents and requires explicit user confirmation in the Moonmail UI."
        ),
    }
}

fn queue_archive_moves(archive: &mut Archive, ids: &[MessageId]) -> (usize, usize) {
    let (mut queued, mut skipped) = (0usize, 0usize);
    let target = MoveTarget::Role(MailboxRole::Archive);
    for chunk in ids.chunks(TRANSFER_BATCH) {
        if let Ok(moved) = archive.queue_moves(chunk, None, target) {
            queued += moved;
            continue;
        }
        for id in chunk {
            match archive.queue_moves(&[*id], None, target) {
                Ok(moved) => queued += moved,
                Err(_) => skipped += 1,
            }
        }
    }
    (queued, skipped)
}

#[cfg(test)]
mod tests {
    use {
        crate::{
            action::Action,
            agent::{
                access::{AccessContext, AgentAuth, app_action_capability},
                tools::{self, Effect, TOOLS},
            },
        },
        anyhow::{Context, Result},
        moonmail_core::{MailPredicate, MailboxRole},
        moonmail_store::{
            AgentPreset, Archive, Capability, FileBlobs, IncomingMessage,
            subscriptions::extract_subscription,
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

    fn call_as(root: &Path, key: &SecretString, tool: &str, args: Value) -> Result<Value> {
        tools::call_with_auth(
            root,
            "mcp",
            &AgentAuth::Key(key.clone()),
            tool,
            args.as_object().context("args")?,
        )
    }

    #[test]
    fn subscription_decide_approve_restore_and_auto_archive_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let mut archive = Archive::open(dir.path())?;
        let acc = "me@example.org";
        let inbox = archive.mailbox(acc, "INBOX")?;
        let arch = archive.mailbox(acc, "Archive")?;
        archive.mailbox_server_role(inbox, Some(MailboxRole::Inbox))?;
        archive.mailbox_server_role(arch, Some(MailboxRole::Archive))?;

        for i in 1..=4 {
            let hdrs = concat!(
                "List-Id: Alerts <alerts.noisy.example>\r\n",
                "List-Unsubscribe: <https://unsub.noisy.example/u>\r\n",
                "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            );
            seed(
                &mut archive,
                &blobs,
                acc,
                inbox,
                &format!("a{i}"),
                false,
                100 + i,
                ("Alerts", "alerts@noisy.example"),
                hdrs,
            )?;
        }
        seed(
            &mut archive,
            &blobs,
            acc,
            inbox,
            "g1",
            true,
            200,
            ("Digest", "digest@good.example"),
            "List-Unsubscribe: <https://good.example/u>\r\n",
        )?;
        drop(archive);

        // Approve -> shows in `approved`, removed from `unhandled`.
        let approved = tools::call(
            dir.path(),
            "cli",
            "subscription_decide",
            json!({"sender_key": "digest@good.example", "decision": "approve"})
                .as_object()
                .context("args")?,
        )?;
        assert_eq!(approved["status"], "approved");
        let list_approved = tools::call(
            dir.path(),
            "cli",
            "subscriptions",
            json!({"filter": "approved"}).as_object().context("args")?,
        )?;
        assert_eq!(list_approved["total"], 1);
        assert_eq!(
            list_approved["items"][0]["sender_key"],
            "digest@good.example"
        );

        // Restore -> returns to `unhandled`.
        let restored = tools::call(
            dir.path(),
            "cli",
            "subscription_decide",
            json!({"sender_key": "digest@good.example", "decision": "restore"})
                .as_object()
                .context("args")?,
        )?;
        assert!(restored["status"].is_null());
        let list_unhandled = tools::call(
            dir.path(),
            "cli",
            "subscriptions",
            json!({"filter": "unhandled"}).as_object().context("args")?,
        )?;
        assert_eq!(list_unhandled["total"], 2);

        // Auto-archive without archiving existing messages creates rule and links rule_id.
        let auto_future = tools::call(
            dir.path(),
            "cli",
            "subscription_decide",
            json!({"sender_key": "alerts.noisy.example", "decision": "auto_archive"})
                .as_object()
                .context("args")?,
        )?;
        let rule_id = auto_future["rule_id"].as_i64().context("rule_id")?;
        assert_eq!(auto_future["status"], "auto_archived");
        assert_eq!(auto_future["messages_queued"], 0);
        let rules = Archive::open(dir.path())?.keyword_rules()?;
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].id, rule_id);
        assert_eq!(
            (rules[0].mailbox, rules[0].destination),
            (inbox, Some(arch))
        );
        assert_eq!(
            rules[0].predicate,
            MailPredicate::List("alerts.noisy.example".into())
        );

        // Auto-archive with `archive_existing: true` reuses rule and queues existing Inbox mail.
        let auto_all = tools::call(
            dir.path(),
            "cli",
            "subscription_decide",
            json!({
                "sender_key": "alerts.noisy.example",
                "decision": "auto_archive",
                "archive_existing": true,
            })
            .as_object()
            .context("args")?,
        )?;
        assert_eq!(auto_all["rule_id"], rule_id);
        assert_eq!(auto_all["messages_queued"], 4);

        let done = tools::call(
            dir.path(),
            "cli",
            "subscriptions",
            json!({"filter": "done"}).as_object().context("args")?,
        )?;
        assert_eq!(done["total"], 1);
        assert_eq!(done["items"][0]["rule_id"], rule_id);
        assert_eq!(done["items"][0]["status"], "auto_archived");
        Ok(())
    }

    #[test]
    fn subscription_decide_enforces_rules_and_move_capabilities_before_mutating() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let mut archive = Archive::open(dir.path())?;
        let inbox_a = archive.mailbox("a@example.org", "INBOX")?;
        let arch_a = archive.mailbox("a@example.org", "Archive")?;
        let inbox_b = archive.mailbox("b@example.org", "INBOX")?;
        let arch_b = archive.mailbox("b@example.org", "Archive")?;
        archive.mailbox_server_role(inbox_a, Some(MailboxRole::Inbox))?;
        archive.mailbox_server_role(arch_a, Some(MailboxRole::Archive))?;
        archive.mailbox_server_role(inbox_b, Some(MailboxRole::Inbox))?;
        archive.mailbox_server_role(arch_b, Some(MailboxRole::Archive))?;

        let hdr = "List-Unsubscribe: <https://news.example/u>\r\n";
        for i in 1..=3 {
            seed(
                &mut archive,
                &blobs,
                "a@example.org",
                inbox_a,
                &format!("onlya{i}"),
                false,
                100 + i,
                ("OnlyA", "onlya@news.example"),
                hdr,
            )?;
        }
        seed(
            &mut archive,
            &blobs,
            "b@example.org",
            inbox_b,
            "onlyb1",
            false,
            200,
            ("OnlyB", "onlyb@news.example"),
            hdr,
        )?;
        seed(
            &mut archive,
            &blobs,
            "a@example.org",
            inbox_a,
            "sh-a",
            false,
            300,
            ("Shared", "shared@news.example"),
            hdr,
        )?;
        seed(
            &mut archive,
            &blobs,
            "b@example.org",
            inbox_b,
            "sh-b",
            false,
            301,
            ("Shared", "shared@news.example"),
            hdr,
        )?;

        // Read-only agent on A.
        let (_, key_ro) = archive.create_agent(
            "ReadOnlyA",
            AgentPreset::ReadOnly,
            &["a@example.org".into()],
        )?;
        // Rules-only agent on A (no Move, no B).
        let (rules_agent, key_rules_only) = archive.create_agent(
            "RulesOnlyA",
            AgentPreset::ReadOnly,
            &["a@example.org".into()],
        )?;
        archive.set_agent_account_capability(
            &rules_agent.id,
            "a@example.org",
            Capability::Rules,
            true,
        )?;
        // Rules + Move agent on A (still no B).
        let (rules_move_agent, key_rules_move) = archive.create_agent(
            "RulesMoveA",
            AgentPreset::ReadOnly,
            &["a@example.org".into()],
        )?;
        archive.set_agent_account_capability(
            &rules_move_agent.id,
            "a@example.org",
            Capability::Rules,
            true,
        )?;
        archive.set_agent_account_capability(
            &rules_move_agent.id,
            "a@example.org",
            Capability::Move,
            true,
        )?;
        drop(archive);

        // Read-only agent cannot see or invoke `subscription_decide`.
        let ro_ctx = AccessContext::resolve(dir.path(), &AgentAuth::Key(key_ro.clone()))?;
        assert!(
            !tools::visible_tools(&ro_ctx)
                .iter()
                .any(|t| t.name == "subscription_decide")
        );
        assert!(
            call_as(
                dir.path(),
                &key_ro,
                "subscription_decide",
                json!({"sender_key": "onlya@news.example", "decision": "approve"}),
            )
            .is_err()
        );

        // Rules-only agent on A: `archive_existing: true` MUST fail BEFORE creating any rule
        // or writing `subscription_state`.
        assert!(
            call_as(
                dir.path(),
                &key_rules_only,
                "subscription_decide",
                json!({
                    "sender_key": "onlya@news.example",
                    "decision": "auto_archive",
                    "archive_existing": true,
                }),
            )
            .is_err()
        );
        let check = Archive::open(dir.path())?;
        assert!(
            check.keyword_rules()?.is_empty(),
            "denied auto_archive with archive_existing must not create a rule"
        );
        assert!(
            check
                .subscription_by_key("onlya@news.example")?
                .context("onlya summary")?
                .status
                .is_none(),
            "denied auto_archive must not update subscription_state"
        );
        drop(check);

        // Rules-only agent on A cannot mutate B's sender or a multi-account sender spanning B.
        assert!(
            call_as(
                dir.path(),
                &key_rules_only,
                "subscription_decide",
                json!({"sender_key": "onlyb@news.example", "decision": "approve"}),
            )
            .is_err()
        );
        assert!(
            call_as(
                dir.path(),
                &key_rules_only,
                "subscription_decide",
                json!({"sender_key": "shared@news.example", "decision": "auto_archive"}),
            )
            .is_err()
        );

        // Rules-only agent on A CAN run `auto_archive` when `archive_existing: false`.
        let ok_future = call_as(
            dir.path(),
            &key_rules_only,
            "subscription_decide",
            json!({
                "sender_key": "onlya@news.example",
                "decision": "auto_archive",
                "archive_existing": false,
            }),
        )?;
        assert_eq!(ok_future["messages_queued"], 0);

        // Rules + Move agent on A CAN run `auto_archive` with `archive_existing: true`.
        let ok_move = call_as(
            dir.path(),
            &key_rules_move,
            "subscription_decide",
            json!({
                "sender_key": "onlya@news.example",
                "decision": "auto_archive",
                "archive_existing": true,
            }),
        )?;
        assert_eq!(ok_move["messages_queued"], 3);
        Ok(())
    }

    #[test]
    fn no_agent_tool_or_app_action_fires_one_click_http_unsubscribe() -> Result<()> {
        // 1. Registered tools include `subscriptions` (Read) and `subscription_decide` (Rules),
        //    and NO tool exposes autonomous one-click HTTP POST unsubscribe.
        let read_tool = tools::find("subscriptions").context("subscriptions tool registered")?;
        assert!(read_tool.effect == Effect::Read);
        assert_eq!(read_tool.capability, Some(Capability::Read));

        let decide_tool =
            tools::find("subscription_decide").context("subscription_decide tool registered")?;
        assert!(decide_tool.effect == Effect::Write);
        assert_eq!(decide_tool.capability, Some(Capability::Rules));
        assert!(
            decide_tool.about.to_ascii_lowercase().contains("one-click")
                && decide_tool.about.to_ascii_lowercase().contains("user"),
            "tool description must document that one-click unsubscribe requires user confirmation"
        );
        for tool in TOOLS {
            let lower = tool.name.to_ascii_lowercase();
            assert!(
                !lower.contains("unsubscribe") && !lower.contains("one_click"),
                "no MCP/CLI tool may expose one-click unsubscribe: found `{}`",
                tool.name
            );
        }

        // 2. Attempting to pass `unsubscribe` or `one_click` to `subscription_decide` is refused.
        let dir = tempfile::tempdir()?;
        let _archive = Archive::open(dir.path())?;
        for bad in ["unsubscribe", "one_click", "one_click_unsubscribe"] {
            let Err(err) = tools::call(
                dir.path(),
                "cli",
                "subscription_decide",
                json!({"sender_key": "promo@example.org", "decision": bad})
                    .as_object()
                    .context("args")?,
            ) else {
                anyhow::bail!("expected refusal for `{bad}`");
            };
            assert!(
                err.to_string().to_ascii_lowercase().contains("one-click"),
                "expected refusal explaining one-click policy for `{bad}`, got: {err}"
            );
        }

        // 3. UI `app_action` also forbids one-click unsubscribe actions for agents.
        assert!(app_action_capability(Action::SubscriptionsConfirmUnsubscribe).is_none());
        assert!(app_action_capability(Action::SubscriptionsPrepareUnsubscribe).is_none());
        Ok(())
    }

    #[test]
    fn subscription_decide_multi_account_auto_archive_and_restore_disables_all_rules() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let mut archive = Archive::open(dir.path())?;
        let (work, personal) = ("work@example.org", "personal@example.org");
        let (in_w, arch_w) = (
            archive.mailbox(work, "INBOX")?,
            archive.mailbox(work, "Archive")?,
        );
        let (in_p, arch_p) = (
            archive.mailbox(personal, "INBOX")?,
            archive.mailbox(personal, "Archive")?,
        );
        for (mb, role) in [
            (in_w, MailboxRole::Inbox),
            (arch_w, MailboxRole::Archive),
            (in_p, MailboxRole::Inbox),
            (arch_p, MailboxRole::Archive),
        ] {
            archive.mailbox_server_role(mb, Some(role))?;
        }
        let shared = ("Shared", "shared@news.example");
        let hdr = "List-Unsubscribe: <https://news.example/u>\r\n";
        seed(
            &mut archive,
            &blobs,
            work,
            in_w,
            "w1",
            false,
            100,
            shared,
            hdr,
        )?;
        seed(
            &mut archive,
            &blobs,
            personal,
            in_p,
            "p1",
            false,
            200,
            shared,
            hdr,
        )?;
        drop(archive);

        // MCP auto_archive creates rules in BOTH accounts.
        let res = tools::call(
            dir.path(),
            "cli",
            "subscription_decide",
            json!({"sender_key": shared.1, "decision": "auto_archive"})
                .as_object()
                .context("args")?,
        )?;
        assert_eq!(res["rules"].as_array().context("rules")?.len(), 2);
        let rules = Archive::open(dir.path())?.keyword_rules()?;
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().all(|r| r.enabled));

        // MCP restore disables ALL linked rules across BOTH accounts.
        let restored = tools::call(
            dir.path(),
            "cli",
            "subscription_decide",
            json!({"sender_key": shared.1, "decision": "restore"})
                .as_object()
                .context("args")?,
        )?;
        assert_eq!(restored["disabled_rules"], 2);
        assert!(restored["status"].is_null());
        let rules_after = Archive::open(dir.path())?.keyword_rules()?;
        assert_eq!(rules_after.len(), 2);
        assert!(rules_after.iter().all(|r| !r.enabled));
        assert!(
            Archive::open(dir.path())?
                .subscription_rule_ids(shared.1)?
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn subscription_decide_blocks_disabling_linked_rules_in_ungranted_account_after_trash()
    -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let mut archive = Archive::open(dir.path())?;
        let (work, personal) = ("work@example.org", "personal@example.org");
        let (in_w, arch_w) = (
            archive.mailbox(work, "INBOX")?,
            archive.mailbox(work, "Archive")?,
        );
        let (in_p, arch_p, trash_p) = (
            archive.mailbox(personal, "INBOX")?,
            archive.mailbox(personal, "Archive")?,
            archive.mailbox(personal, "Trash")?,
        );
        for (mb, role) in [
            (in_w, MailboxRole::Inbox),
            (arch_w, MailboxRole::Archive),
            (in_p, MailboxRole::Inbox),
            (arch_p, MailboxRole::Archive),
            (trash_p, MailboxRole::Trash),
        ] {
            archive.mailbox_server_role(mb, Some(role))?;
        }
        let shared = ("Shared", "shared@news.example");
        let hdr = "List-Unsubscribe: <https://news.example/u>\r\n";
        seed(
            &mut archive,
            &blobs,
            work,
            in_w,
            "w1",
            false,
            100,
            shared,
            hdr,
        )?;
        seed(
            &mut archive,
            &blobs,
            personal,
            in_p,
            "p1",
            false,
            200,
            shared,
            hdr,
        )?;
        let (agent, key) =
            archive.create_agent("Work Rules Only", AgentPreset::ReadOnly, &[work.into()])?;
        archive.set_agent_account_capability(&agent.id, work, Capability::Rules, true)?;
        drop(archive);

        // Auto-archive creates linked rules in BOTH accounts via local CLI.
        tools::call(
            dir.path(),
            "cli",
            "subscription_decide",
            json!({"sender_key": shared.1, "decision": "auto_archive"})
                .as_object()
                .context("args")?,
        )?;

        // Move personal's copy into Trash so `subscription_accounts` only sees `work`.
        let mut archive = Archive::open(dir.path())?;
        let personal_ids = archive.subscription_message_ids(shared.1, true, 10)?;
        let personal_msg = personal_ids
            .into_iter()
            .find(|id| archive.message_account(*id).ok().as_deref() == Some(personal))
            .context("personal message")?;
        archive.queue_moves(
            &[personal_msg],
            Some(in_p),
            moonmail_store::MoveTarget::Folder(trash_p),
        )?;
        assert_eq!(archive.subscription_accounts(shared.1)?, vec![work]);
        assert_eq!(
            archive.subscription_rule_accounts(shared.1)?,
            vec![personal.to_owned(), work.to_owned()]
        );
        drop(archive);

        // Work-only agent cannot restore or approve while personal owns a linked rule.
        for decision in ["restore", "approve"] {
            assert!(
                call_as(
                    dir.path(),
                    &key,
                    "subscription_decide",
                    json!({"sender_key": shared.1, "decision": decision}),
                )
                .is_err(),
                "expected `{decision}` to be refused for ungranted linked rule account"
            );
        }
        let rules = Archive::open(dir.path())?.keyword_rules()?;
        assert_eq!(rules.len(), 2);
        assert!(
            rules.iter().all(|r| r.enabled),
            "personal's auto-archive rule must remain enabled"
        );

        // Also test legacy `subscription_state.rule_id` with no `subscription_rules` row.
        let personal_rule_id = rules
            .iter()
            .find(|r| r.mailbox == in_p)
            .context("personal rule")?
            .id;
        let conn = rusqlite::Connection::open(dir.path().join("archive.sqlite3"))?;
        conn.execute(
            "DELETE FROM subscription_rules WHERE sender_key = ?1",
            [shared.1],
        )?;
        conn.execute(
            "UPDATE subscription_state SET rule_id = ?1 WHERE sender_key = ?2",
            rusqlite::params![personal_rule_id, shared.1],
        )?;
        drop(conn);

        for decision in ["restore", "approve"] {
            assert!(
                call_as(
                    dir.path(),
                    &key,
                    "subscription_decide",
                    json!({"sender_key": shared.1, "decision": decision}),
                )
                .is_err(),
                "expected `{decision}` to be refused for legacy subscription_state.rule_id"
            );
        }
        let legacy_rule = Archive::open(dir.path())?
            .keyword_rules()?
            .into_iter()
            .find(|r| r.id == personal_rule_id)
            .context("legacy personal rule")?;
        assert!(
            legacy_rule.enabled,
            "legacy linked rule in ungranted account must remain enabled"
        );
        Ok(())
    }
}
