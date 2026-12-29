//! Mutating Reply Zero thread states (done, state override, snooze).

use {
    super::*,
    moonmail_store::reply_zero::{ReplySource, ReplyState},
};

pub(super) fn reply_zero_mark_done(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        mut archive,
        ..
    } = call;
    let account = args.required("account")?.trim();
    let thread_ref = args.required("thread_ref")?.trim();
    access.require(account, Capability::Flags)?;
    let updated = archive.mark_reply_thread_done(account, thread_ref)?;
    Ok(WriteOutcome {
        value: json!({
            "account": account,
            "thread_ref": thread_ref,
            "updated": updated,
        }),
        summary: format!("Marked Reply Zero thread `{thread_ref}` done"),
        account: account.to_owned(),
        undo: None,
    })
}

pub(super) fn reply_zero_set_state(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        mut archive,
        ..
    } = call;
    let account = args.required("account")?.trim();
    let thread_ref = args.required("thread_ref")?.trim();
    access.require(account, Capability::Flags)?;
    let state_raw = args.required("state")?.trim();
    let state = ReplyState::parse(state_raw).with_context(|| {
        format!("Invalid `state` `{state_raw}`; expected `to_reply`, `awaiting_reply`, or `none`")
    })?;
    let reason = args.text("reason").unwrap_or_default().trim();
    archive.set_reply_thread_state(account, thread_ref, state, ReplySource::Ai, reason)?;
    Ok(WriteOutcome {
        value: json!({
            "account": account,
            "thread_ref": thread_ref,
            "state": state.as_str(),
            "source": ReplySource::Ai.as_str(),
            "reason": reason,
        }),
        summary: format!(
            "Set Reply Zero thread `{thread_ref}` to `{}`",
            state.as_str()
        ),
        account: account.to_owned(),
        undo: None,
    })
}

pub(super) fn reply_zero_snooze(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        mut archive,
        ..
    } = call;
    let account = args.required("account")?.trim();
    let thread_ref = args.required("thread_ref")?.trim();
    access.require(account, Capability::Flags)?;
    let days = args.required_integer("days")?;
    anyhow::ensure!((1..=90).contains(&days), "`days` must be between 1 and 90");
    let until = chrono::Utc::now().timestamp() + days * 86_400;
    let updated = archive.snooze_reply_thread(account, thread_ref, until)?;
    Ok(WriteOutcome {
        value: json!({
            "account": account,
            "thread_ref": thread_ref,
            "days": days,
            "snoozed_until": until,
            "updated": updated,
        }),
        summary: format!("Snoozed Reply Zero thread `{thread_ref}` for {days} day(s)"),
        account: account.to_owned(),
        undo: None,
    })
}

#[cfg(test)]
mod tests {
    use {
        crate::agent::{
            access::{AccessContext, AgentAuth},
            tools::{self, visible_tools},
        },
        anyhow::{Context, Result},
        moonmail_core::MessageId,
        moonmail_mime::StalwartParser,
        moonmail_store::{
            AgentPreset, Archive, Capability, FileBlobs, IncomingMessage,
            reply_zero::{ReplySource, ReplyState},
        },
        secrecy::SecretString,
        serde_json::{Value, json},
        std::path::Path,
    };

    fn call_local(root: &Path, tool: &str, args: Value) -> Result<Value> {
        tools::call(root, "mcp", tool, args.as_object().context("args")?)
    }

    fn call_key(root: &Path, key: &SecretString, tool: &str, args: Value) -> Result<Value> {
        tools::call_with_auth(
            root,
            "mcp",
            &AgentAuth::Key(key.clone()),
            tool,
            args.as_object().context("args")?,
        )
    }

    fn seed_threads(root: &Path) -> Result<((MessageId, String), (MessageId, String))> {
        let mut archive = Archive::open(root)?;
        let blobs = FileBlobs::new(root);
        let parser = StalwartParser::default();
        let old = chrono::Utc::now().timestamp() - 7 * 86_400;

        let inbox_a = archive.mailbox("a@example.org", "INBOX")?;
        let inbox_b = archive.mailbox("b@example.org", "INBOX")?;

        let msg_a = archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: "a@example.org",
                mailbox: inbox_a,
                origin: "rz-write-a",
                epoch: 1,
                uid: None,
                seen: false,
                starred: false,
                received_at: old,
                raw: b"Message-ID: <w-a@ex>\r\nFrom: Alice <alice@client.org>\r\nTo: a@example.org\r\nSubject: Thread A\r\n\r\nNeed answer",
            },
        )?;
        let msg_b = archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: "b@example.org",
                mailbox: inbox_b,
                origin: "rz-write-b",
                epoch: 1,
                uid: None,
                seen: false,
                starred: false,
                received_at: old,
                raw: b"Message-ID: <w-b@ex>\r\nFrom: Bob <bob@client.org>\r\nTo: b@example.org\r\nSubject: Thread B\r\n\r\nNeed answer",
            },
        )?;
        archive.rebuild_reply_threads()?;
        let now = chrono::Utc::now().timestamp();
        let ref_a = archive
            .reply_zero_for_message(msg_a, now)?
            .context("thread A")?
            .thread_ref;
        let ref_b = archive
            .reply_zero_for_message(msg_b, now)?
            .context("thread B")?
            .thread_ref;
        Ok(((msg_a, ref_a), (msg_b, ref_b)))
    }

    #[test]
    fn reply_zero_write_tools_round_trip_and_persist_ai_state() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ((msg_a, ref_a), (_, ref_b)) = seed_threads(dir.path())?;

        // 1. Set state with AI source + reason, verify persisted across recompute.
        let set_res = call_local(
            dir.path(),
            "reply_zero_set_state",
            json!({
                "account": "a@example.org",
                "thread_ref": ref_a,
                "state": "awaiting_reply",
                "reason": "Waiting on Alice's confirmation",
            }),
        )?;
        assert_eq!(set_res["state"], "awaiting_reply");
        assert_eq!(set_res["source"], "ai");
        assert!(set_res["action_id"].as_str().is_some());

        {
            let mut archive = Archive::open(dir.path())?;
            archive.recompute_reply_thread("a@example.org", msg_a)?;
            let item = archive
                .reply_zero_for_message(msg_a, chrono::Utc::now().timestamp())?
                .context("item after recompute")?;
            assert_eq!(item.state, ReplyState::AwaitingReply);
            assert_eq!(item.source, ReplySource::Ai);
            assert_eq!(item.reason, "Waiting on Alice's confirmation");
        }

        // Invalid state rejected.
        assert!(
            call_local(
                dir.path(),
                "reply_zero_set_state",
                json!({
                    "account": "a@example.org",
                    "thread_ref": ref_a,
                    "state": "invalid",
                }),
            )
            .is_err()
        );

        // 2. Snooze bounds validation and round-trip.
        assert!(
            call_local(
                dir.path(),
                "reply_zero_snooze",
                json!({ "account": "a@example.org", "thread_ref": ref_a, "days": 0 }),
            )
            .is_err()
        );
        assert!(
            call_local(
                dir.path(),
                "reply_zero_snooze",
                json!({ "account": "a@example.org", "thread_ref": ref_a, "days": 91 }),
            )
            .is_err()
        );
        let snoozed = call_local(
            dir.path(),
            "reply_zero_snooze",
            json!({ "account": "a@example.org", "thread_ref": ref_a, "days": 3 }),
        )?;
        assert_eq!(snoozed["updated"], true);
        assert_eq!(snoozed["days"], 3);
        let list_after_snooze = call_local(dir.path(), "reply_zero", json!({ "tab": "all" }))?;
        assert_eq!(list_after_snooze["counts"]["awaiting_reply"], 0);

        // 3. Mark done hides thread B.
        let done = call_local(
            dir.path(),
            "reply_zero_mark_done",
            json!({ "account": "b@example.org", "thread_ref": ref_b }),
        )?;
        assert_eq!(done["updated"], true);
        let list_after_done = call_local(dir.path(), "reply_zero", json!({ "tab": "all" }))?;
        assert_eq!(list_after_done["counts"]["to_reply"], 0);
        assert_eq!(
            list_after_done["items"].as_array().context("items")?.len(),
            0
        );

        // 4. Setting state to `none` clears thread and survives recompute on same message.
        call_local(
            dir.path(),
            "reply_zero_set_state",
            json!({
                "account": "a@example.org",
                "thread_ref": ref_a,
                "state": "none",
                "reason": "No reply needed",
            }),
        )?;
        let mut archive = Archive::open(dir.path())?;
        archive.recompute_reply_thread("a@example.org", msg_a)?;
        assert!(
            archive
                .reply_zero_for_message(msg_a, chrono::Utc::now().timestamp())?
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn reply_zero_write_tools_enforce_visibility_and_per_account_isolation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ((_, ref_a), (_, ref_b)) = seed_threads(dir.path())?;

        let mut archive = Archive::open(dir.path())?;
        let (_, key_readonly) = archive.create_agent(
            "ReadOnlyA",
            AgentPreset::ReadOnly,
            &["a@example.org".to_owned()],
        )?;
        let (agent_flags_a, key_flags_a) = archive.create_agent(
            "FlagsOnlyA",
            AgentPreset::ReadOnly,
            &["a@example.org".to_owned()],
        )?;
        archive.set_agent_account_capability(
            &agent_flags_a.id,
            "a@example.org",
            Capability::Flags,
            true,
        )?;
        drop(archive);

        let write_names = [
            "reply_zero_mark_done",
            "reply_zero_set_state",
            "reply_zero_snooze",
        ];

        // ReadOnly agent cannot see or invoke any Reply Zero write tool.
        let ctx_ro = AccessContext::resolve(dir.path(), &AgentAuth::Key(key_readonly.clone()))?;
        let visible_ro: Vec<_> = visible_tools(&ctx_ro).into_iter().map(|t| t.name).collect();
        for name in write_names {
            assert!(
                !visible_ro.contains(&name),
                "ReadOnly should not see {name}"
            );
        }
        assert!(
            call_key(
                dir.path(),
                &key_readonly,
                "reply_zero_mark_done",
                json!({ "account": "a@example.org", "thread_ref": ref_a }),
            )
            .is_err()
        );

        // Agent with Flags on A sees all 3 tools, can mutate A, and is denied on B.
        let ctx_a = AccessContext::resolve(dir.path(), &AgentAuth::Key(key_flags_a.clone()))?;
        let visible_a: Vec<_> = visible_tools(&ctx_a).into_iter().map(|t| t.name).collect();
        for name in write_names {
            assert!(visible_a.contains(&name), "FlagsA should see {name}");
        }

        // Denied on account B for all 3 write tools.
        assert!(
            call_key(
                dir.path(),
                &key_flags_a,
                "reply_zero_mark_done",
                json!({ "account": "b@example.org", "thread_ref": ref_b }),
            )
            .is_err()
        );
        assert!(
            call_key(
                dir.path(),
                &key_flags_a,
                "reply_zero_set_state",
                json!({
                    "account": "b@example.org",
                    "thread_ref": ref_b,
                    "state": "none",
                }),
            )
            .is_err()
        );
        assert!(
            call_key(
                dir.path(),
                &key_flags_a,
                "reply_zero_snooze",
                json!({ "account": "b@example.org", "thread_ref": ref_b, "days": 2 }),
            )
            .is_err()
        );

        // Allowed on account A.
        let ok_snooze = call_key(
            dir.path(),
            &key_flags_a,
            "reply_zero_snooze",
            json!({ "account": "a@example.org", "thread_ref": ref_a, "days": 2 }),
        )?;
        assert_eq!(ok_snooze["updated"], true);
        let ok_state = call_key(
            dir.path(),
            &key_flags_a,
            "reply_zero_set_state",
            json!({
                "account": "a@example.org",
                "thread_ref": ref_a,
                "state": "to_reply",
                "reason": "Needs response",
            }),
        )?;
        assert_eq!(ok_state["state"], "to_reply");
        let ok_done = call_key(
            dir.path(),
            &key_flags_a,
            "reply_zero_mark_done",
            json!({ "account": "a@example.org", "thread_ref": ref_a }),
        )?;
        assert_eq!(ok_done["updated"], true);
        Ok(())
    }
}
