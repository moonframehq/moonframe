//! Reading Meeting Briefs: cached dossiers or live Tier 1 dossier assembly.

use {
    super::*,
    moonmail_store::meeting_briefs::{
        BriefParticipantInput, MeetingBrief, MeetingDossierInput, now_unix,
    },
};

pub(super) fn meeting_brief(call: Call<'_>) -> Result<Value> {
    let Call {
        root,
        access,
        args,
        archive,
    } = call;

    let account = args.text("account").map(str::trim).unwrap_or_default();
    let calendar_id = args.text("calendar_id").map(str::trim).unwrap_or_default();
    let event_id = args.text("event_id").map(str::trim).unwrap_or_default();
    let title = args.text("title").map(str::trim).unwrap_or_default();
    let event_start = args.text("event_start").map(str::trim).unwrap_or_default();
    let participants_raw = args.text("participants").map(str::trim).unwrap_or_default();

    if !account.is_empty() {
        access.require(account, Capability::Read)?;
    } else {
        access.require_any(Capability::Read)?;
    }

    let parsed_participants = parse_participants(participants_raw);
    if !participants_raw.is_empty() && parsed_participants.is_empty() {
        bail!("`participants` must contain at least one valid email address");
    }

    let own_addresses = readable_own_addresses(root, access, account);

    // Keyed agents NEVER read or return an unfiltered cross-account cached
    // brief or cross-account AI summary; they always assemble directly in SQL
    // scoped to their allowed accounts.
    if access.agent().is_some() {
        if parsed_participants.is_empty() {
            bail!("Missing `participants` (comma-separated attendee emails)");
        }
        let allowed_accounts = access.allowed_accounts(root, &archive, Capability::Read)?;
        let input = MeetingDossierInput {
            account: account.to_owned(),
            calendar_id: calendar_id.to_owned(),
            event_id: event_id.to_owned(),
            event_title: title.to_owned(),
            event_start: event_start.to_owned(),
            participants: parsed_participants,
            own_addresses,
            ..Default::default()
        };
        let dossier =
            archive.build_meeting_dossier_for_accounts(&input, allowed_accounts.as_deref())?;
        let brief = MeetingBrief {
            last_mail_id: dossier.last_mail_id,
            dossier,
            ai_summary: None,
            generated_at: now_unix(),
        };
        return Ok(json!({
            "cached": false,
            "brief": brief,
        }));
    }

    let cached = if !event_id.is_empty() && !account.is_empty() && !calendar_id.is_empty() {
        archive.load_meeting_brief_occurrence(account, calendar_id, event_id, "", event_start)?
    } else {
        None
    };

    if let Some(mut brief) = cached.clone()
        && cache_matches_request(
            &archive,
            &brief,
            title,
            event_start,
            &parsed_participants,
            &own_addresses,
        )
    {
        archive.refresh_meeting_brief_live_state(&mut brief)?;
        return Ok(json!({
            "cached": true,
            "brief": brief,
        }));
    }

    let participants = if !parsed_participants.is_empty() {
        parsed_participants
    } else if let Some(ref stale) = cached {
        stale
            .dossier
            .attendees
            .iter()
            .map(|a| BriefParticipantInput {
                email: a.email.clone(),
                name: a.name.clone(),
                rsvp_status: a.rsvp_status.clone(),
                is_organizer: a.is_organizer,
                is_resource: false,
            })
            .collect()
    } else {
        bail!(
            "Missing `participants` (comma-separated attendee emails) and no cached brief found for that event"
        );
    };

    let fallback = cached.as_ref().map(|b| &b.dossier);
    let input = MeetingDossierInput {
        account: account.to_owned(),
        calendar_id: calendar_id.to_owned(),
        event_id: event_id.to_owned(),
        recurrence_id: fallback.map_or_else(String::new, |d| d.recurrence_id.clone()),
        event_etag: fallback.map_or_else(String::new, |d| d.event_etag.clone()),
        event_title: if !title.is_empty() {
            title.to_owned()
        } else {
            fallback.map_or_else(String::new, |d| d.event_title.clone())
        },
        event_start: if !event_start.is_empty() {
            event_start.to_owned()
        } else {
            fallback.map_or_else(String::new, |d| d.event_start.clone())
        },
        event_end: fallback.map_or_else(String::new, |d| d.event_end.clone()),
        event_start_unix: None,
        location: fallback.map_or_else(String::new, |d| d.location.clone()),
        notes_preview: fallback.map_or_else(String::new, |d| d.notes_preview.clone()),
        participants,
        own_addresses,
    };

    let dossier = archive.build_meeting_dossier(&input)?;
    let brief = MeetingBrief {
        last_mail_id: dossier.last_mail_id,
        dossier,
        ai_summary: None,
        generated_at: now_unix(),
    };
    Ok(json!({
        "cached": false,
        "brief": brief,
    }))
}

fn parse_participants(raw: &str) -> Vec<BriefParticipantInput> {
    let mut out = Vec::new();
    for part in raw.split([',', ';']) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (name, email) = if let Some(lt) = trimmed.rfind('<')
            && let Some(gt_rel) = trimmed[lt + 1..].find('>')
        {
            let email = trimmed[lt + 1..lt + 1 + gt_rel].trim();
            let name = trimmed[..lt].trim().trim_matches('"').trim();
            (name, email)
        } else {
            ("", trimmed)
        };
        if !email.contains('@') {
            continue;
        }
        out.push(BriefParticipantInput {
            email: email.to_owned(),
            name: name.to_owned(),
            rsvp_status: "unknown".into(),
            is_organizer: false,
            is_resource: false,
        });
    }
    out
}

fn readable_own_addresses(root: &Path, access: &AccessContext, account: &str) -> Vec<String> {
    let mut own = Vec::new();
    if !account.is_empty() {
        own.push(account.to_owned());
    }
    if let Ok(accounts) = Account::load_all(root) {
        for acct in accounts {
            if access.allows(&acct.email, Capability::Read)
                && !own.iter().any(|e| e.eq_ignore_ascii_case(&acct.email))
            {
                own.push(acct.email);
            }
        }
    }
    own
}

fn cache_matches_request(
    archive: &Archive,
    cached: &MeetingBrief,
    title: &str,
    event_start: &str,
    requested_participants: &[BriefParticipantInput],
    own_addresses: &[String],
) -> bool {
    if !title.is_empty() && cached.dossier.event_title != title {
        return false;
    }
    if !event_start.is_empty() && cached.dossier.event_start != event_start {
        return false;
    }
    if !requested_participants.is_empty() {
        let cached_emails: HashSet<String> = cached
            .dossier
            .attendees
            .iter()
            .map(|a| a.email.trim().to_ascii_lowercase())
            .collect();
        let own_set: HashSet<String> = own_addresses
            .iter()
            .map(|a| a.trim().to_ascii_lowercase())
            .collect();
        for p in requested_participants {
            let key = p.email.trim().to_ascii_lowercase();
            if own_set.contains(&key) {
                continue;
            }
            if !cached_emails.contains(&key) {
                return false;
            }
        }
    }
    let check_emails: Vec<String> = if !requested_participants.is_empty() {
        requested_participants
            .iter()
            .map(|p| p.email.clone())
            .collect()
    } else {
        cached
            .dossier
            .attendees
            .iter()
            .map(|a| a.email.clone())
            .collect()
    };
    let latest_id = archive
        .latest_relevant_mail_id(
            &check_emails,
            &cached.dossier.event_title,
            &cached.dossier.event_start,
            None,
        )
        .unwrap_or(cached.last_mail_id);
    latest_id <= cached.last_mail_id
}

#[cfg(test)]
mod tests {
    use {
        crate::agent::{
            access::AgentAuth,
            tools::{call, call_with_auth},
        },
        anyhow::{Context, Result},
        moonmail_core::MessageId,
        moonmail_mime::StalwartParser,
        moonmail_store::{
            AgentPreset, Archive, FileBlobs, IncomingMessage,
            meeting_briefs::{MeetingBrief, MeetingDossierInput, now_unix},
        },
        serde_json::{Value, json},
        std::path::Path,
    };

    #[allow(clippy::too_many_arguments)]
    fn ingest(
        archive: &mut Archive,
        blobs: &FileBlobs,
        account: &str,
        mailbox: i64,
        origin: &str,
        from: &str,
        to: &str,
        subject: &str,
        date: i64,
    ) -> Result<i64> {
        let raw = format!(
            "From: {from}\r\nTo: {to}\r\nSubject: {subject}\r\nMessage-ID: <{origin}@test>\r\n\r\nHello regarding {subject}.\r\n"
        );
        let id = archive.ingest(
            &StalwartParser::default(),
            blobs,
            IncomingMessage {
                account,
                mailbox,
                origin,
                epoch: 1,
                uid: None,
                seen: false,
                starred: false,
                received_at: date,
                raw: raw.as_bytes(),
            },
        )?;
        Ok(id.0 as i64)
    }

    fn run_trusted(root: &Path, args: Value) -> Result<Value> {
        call(
            root,
            "mcp",
            "meeting_brief",
            args.as_object().context("args object")?,
        )
    }

    #[test]
    fn meeting_brief_tool_assembles_dossier_with_correspondence_related_and_open_loops()
    -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path().join("blobs"));
        let mut archive = Archive::open(dir.path())?;
        let inbox = archive.mailbox("me@acme.com", "INBOX")?;
        let sent = archive.mailbox("me@acme.com", "Sent")?;
        let now = now_unix();

        let inbound_id = ingest(
            &mut archive,
            &blobs,
            "me@acme.com",
            inbox,
            "m1",
            "Alice Chen <alice@partner.io>",
            "me@acme.com",
            "Apollo contract redlines?",
            now - 3_600,
        )?;
        let _outbound_id = ingest(
            &mut archive,
            &blobs,
            "me@acme.com",
            sent,
            "m2",
            "me@acme.com",
            "alice@partner.io",
            "Kickoff notes",
            now - 7_200,
        )?;
        let related_id = ingest(
            &mut archive,
            &blobs,
            "me@acme.com",
            inbox,
            "m3",
            "finance@acme.com",
            "me@acme.com",
            "Apollo pricing sheet",
            now - 1_800,
        )?;
        archive.rebuild_reply_threads()?;
        drop(archive);

        let res = run_trusted(
            dir.path(),
            json!({
                "title": "Apollo Renewal",
                "participants": "alice@partner.io, Sam Patel <sam@partner.io>",
                "account": "me@acme.com",
            }),
        )?;

        assert_eq!(res["cached"], false);
        let dossier = &res["brief"]["dossier"];
        let attendees = dossier["attendees"].as_array().context("attendees")?;
        assert_eq!(attendees.len(), 2);

        let alice = attendees
            .iter()
            .find(|a| a["email"] == "alice@partner.io")
            .context("alice attendee")?;
        assert_eq!(alice["is_external"], true);
        assert_eq!(alice["sent_count"], 1);
        assert_eq!(alice["received_count"], 1);
        assert_eq!(alice["first_time_contact"], false);
        assert_eq!(
            alice["recent_messages"].as_array().map(Vec::len),
            Some(2),
            "expected both Alice messages"
        );

        let sam = attendees
            .iter()
            .find(|a| a["email"] == "sam@partner.io")
            .context("sam attendee")?;
        assert_eq!(sam["name"], "Sam Patel");
        assert_eq!(sam["first_time_contact"], true);

        let related = dossier["related_messages"]
            .as_array()
            .context("related_messages")?;
        assert!(
            related.iter().any(|m| m["id"] == related_id),
            "expected Apollo pricing message in related_messages: {related:?}"
        );

        let open_loops = dossier["open_loops"].as_array().context("open_loops")?;
        assert!(
            open_loops
                .iter()
                .any(|l| l["message_id"] == inbound_id && l["state"] == "to_reply"),
            "expected Alice's to_reply open loop: {open_loops:?}"
        );
        Ok(())
    }

    #[test]
    fn meeting_brief_tool_refreshes_live_open_loops_on_cache_hit_and_rebuilds_when_stale()
    -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path().join("blobs"));
        let mut archive = Archive::open(dir.path())?;
        let inbox = archive.mailbox("me@acme.com", "INBOX")?;
        let now = now_unix();

        let msg_id = ingest(
            &mut archive,
            &blobs,
            "me@acme.com",
            inbox,
            "c1",
            "alice@partner.io",
            "me@acme.com",
            "Q4 agenda?",
            now - 3_600,
        )?;
        archive.rebuild_reply_threads()?;
        let dossier = archive.build_meeting_dossier(&MeetingDossierInput {
            account: "me@acme.com".into(),
            calendar_id: "primary".into(),
            event_id: "ev-cached".into(),
            event_etag: "\"v1\"".into(),
            event_title: "Q4 Sync".into(),
            event_start: "2026-10-10 10:00 UTC".into(),
            participants: vec![super::BriefParticipantInput {
                email: "alice@partner.io".into(),
                name: "Alice".into(),
                rsvp_status: "accepted".into(),
                is_organizer: true,
                is_resource: false,
            }],
            own_addresses: vec!["me@acme.com".into()],
            ..Default::default()
        })?;
        assert_eq!(dossier.open_loops.len(), 1);
        archive.save_meeting_brief(&MeetingBrief {
            last_mail_id: dossier.last_mail_id,
            dossier,
            ai_summary: Some("Cached executive summary.".into()),
            generated_at: now - 60,
        })?;

        // Mark Reply Zero thread done and message seen AFTER caching.
        let rz = archive
            .reply_zero_for_message(MessageId(msg_id as u64), now)?
            .context("reply zero item")?;
        assert!(archive.mark_reply_thread_done(&rz.account, &rz.thread_ref)?);
        archive.set_seen_for_ids(&[MessageId(msg_id as u64)], true)?;
        drop(archive);

        // Cache hit immediately reflects completed task removal & read flag.
        let cached = run_trusted(
            dir.path(),
            json!({
                "account": "me@acme.com",
                "calendar_id": "primary",
                "event_id": "ev-cached",
            }),
        )?;
        assert_eq!(cached["cached"], true);
        assert_eq!(cached["brief"]["ai_summary"], "Cached executive summary.");
        assert_eq!(
            cached["brief"]["dossier"]["open_loops"]
                .as_array()
                .map(Vec::len),
            Some(0),
            "completed Reply Zero task must be removed on cache hit"
        );
        assert_eq!(
            cached["brief"]["dossier"]["attendees"][0]["recent_messages"][0]["unread"],
            false
        );

        // New mail arrives from Alice -> cache is now stale and rebuilt automatically.
        let mut archive = Archive::open(dir.path())?;
        let newer_id = ingest(
            &mut archive,
            &blobs,
            "me@acme.com",
            inbox,
            "c2",
            "alice@partner.io",
            "me@acme.com",
            "Updated Q4 numbers",
            now - 30,
        )?;
        drop(archive);

        let rebuilt = run_trusted(
            dir.path(),
            json!({
                "account": "me@acme.com",
                "calendar_id": "primary",
                "event_id": "ev-cached",
            }),
        )?;
        assert_eq!(rebuilt["cached"], false);
        assert_eq!(rebuilt["brief"]["last_mail_id"], newer_id);
        assert_eq!(
            rebuilt["brief"]["dossier"]["attendees"][0]["received_count"],
            2
        );

        // Missing both `participants` and cached brief returns an error.
        assert!(run_trusted(dir.path(), json!({ "title": "Empty" })).is_err());
        Ok(())
    }

    #[test]
    fn meeting_brief_tool_separates_recurring_occurrences() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path().join("blobs"));
        let mut archive = Archive::open(dir.path())?;
        let inbox = archive.mailbox("me@acme.com", "INBOX")?;

        let oct_ts = 1_791_626_400i64;
        let dec_ts = 1_796_896_800i64;
        let m_oct = ingest(
            &mut archive,
            &blobs,
            "me@acme.com",
            inbox,
            "r-oct",
            "ops@acme.com",
            "me@acme.com",
            "Helios October roadmap",
            oct_ts - 86_400,
        )?;
        let m_dec = ingest(
            &mut archive,
            &blobs,
            "me@acme.com",
            inbox,
            "r-dec",
            "ops@acme.com",
            "me@acme.com",
            "Helios December roadmap",
            dec_ts - 86_400,
        )?;

        for (start, ts, summary) in [
            ("2026-10-10 10:00 UTC", oct_ts, "Oct summary"),
            ("2026-12-10 10:00 UTC", dec_ts, "Dec summary"),
        ] {
            let d = archive.build_meeting_dossier(&MeetingDossierInput {
                account: "me@acme.com".into(),
                calendar_id: "primary".into(),
                event_id: "ev-recurring".into(),
                event_etag: "\"same-etag\"".into(),
                event_title: "Helios Roadmap".into(),
                event_start: start.into(),
                event_start_unix: Some(ts),
                participants: vec![super::BriefParticipantInput {
                    email: "alice@partner.io".into(),
                    name: "Alice".into(),
                    rsvp_status: "accepted".into(),
                    is_organizer: false,
                    is_resource: false,
                }],
                own_addresses: vec!["me@acme.com".into()],
                ..Default::default()
            })?;
            archive.save_meeting_brief(&MeetingBrief {
                last_mail_id: d.last_mail_id,
                dossier: d,
                ai_summary: Some(summary.into()),
                generated_at: ts,
            })?;
        }
        drop(archive);

        let oct = run_trusted(
            dir.path(),
            json!({
                "account": "me@acme.com",
                "calendar_id": "primary",
                "event_id": "ev-recurring",
                "event_start": "2026-10-10 10:00 UTC",
            }),
        )?;
        assert_eq!(oct["cached"], true);
        assert_eq!(oct["brief"]["ai_summary"], "Oct summary");
        assert_eq!(
            oct["brief"]["dossier"]["event_start"],
            "2026-10-10 10:00 UTC"
        );
        assert_eq!(oct["brief"]["dossier"]["related_messages"][0]["id"], m_oct);

        let dec = run_trusted(
            dir.path(),
            json!({
                "account": "me@acme.com",
                "calendar_id": "primary",
                "event_id": "ev-recurring",
                "event_start": "2026-12-10 10:00 UTC",
            }),
        )?;
        assert_eq!(dec["cached"], true);
        assert_eq!(dec["brief"]["ai_summary"], "Dec summary");
        assert_eq!(
            dec["brief"]["dossier"]["event_start"],
            "2026-12-10 10:00 UTC"
        );
        assert_eq!(dec["brief"]["dossier"]["related_messages"][0]["id"], m_dec);
        Ok(())
    }

    #[test]
    fn meeting_brief_tool_enforces_sql_account_isolation_without_name_count_or_own_leaks()
    -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path().join("blobs"));
        let mut archive = Archive::open(dir.path())?;
        let work_inbox = archive.mailbox("work@acme.com", "INBOX")?;
        let personal_inbox = archive.mailbox("personal@home.org", "INBOX")?;
        let now = now_unix();

        // 6 older work messages from "Alice Work <alice@partner.io>".
        let mut work_ids = Vec::new();
        for i in 0..6 {
            let id = ingest(
                &mut archive,
                &blobs,
                "work@acme.com",
                work_inbox,
                &format!("w{i}"),
                "Alice Work <alice@partner.io>",
                "work@acme.com",
                &format!("Work roadmap {i}?"),
                now - 20_000 + i * 100,
            )?;
            work_ids.push(id);
        }
        // 6 newer personal messages from "Alice Personal <alice@partner.io>".
        let mut personal_ids = Vec::new();
        for i in 0..6 {
            let id = ingest(
                &mut archive,
                &blobs,
                "personal@home.org",
                personal_inbox,
                &format!("p{i}"),
                "Alice Personal <alice@partner.io>",
                "personal@home.org",
                &format!("Private dinner {i}?"),
                now - 1_000 + i * 100,
            )?;
            personal_ids.push(id);
        }
        let personal_related_msg = ingest(
            &mut archive,
            &blobs,
            "personal@home.org",
            personal_inbox,
            "p-rel",
            "bank@home.org",
            "personal@home.org",
            "Zephyr mortgage approval",
            now - 50,
        )?;
        archive.rebuild_reply_threads()?;

        // Save an unfiltered cached brief on work@acme.com containing cross-account data + ai_summary.
        let full_dossier = archive.build_meeting_dossier(&MeetingDossierInput {
            account: "work@acme.com".into(),
            calendar_id: "primary".into(),
            event_id: "ev-mixed".into(),
            event_title: "Zephyr Launch".into(),
            participants: vec![super::BriefParticipantInput {
                email: "alice@partner.io".into(),
                name: String::new(),
                rsvp_status: "accepted".into(),
                is_organizer: false,
                is_resource: false,
            }],
            own_addresses: vec!["work@acme.com".into()],
            ..Default::default()
        })?;
        archive.save_meeting_brief(&MeetingBrief {
            last_mail_id: full_dossier.last_mail_id,
            dossier: full_dossier,
            ai_summary: Some("Mentions private dinner plans from personal account.".into()),
            generated_at: now - 10,
        })?;

        // Agent can read ONLY `work@acme.com`, NOT `personal@home.org`.
        let (_, key) = archive.create_agent(
            "WorkOnlyBriefBot",
            AgentPreset::ReadOnly,
            &["work@acme.com".to_owned()],
        )?;
        drop(archive);

        let call_key = |args: Value| -> Result<Value> {
            call_with_auth(
                dir.path(),
                "mcp",
                &AgentAuth::Key(key.clone()),
                "meeting_brief",
                args.as_object().context("args")?,
            )
        };

        // Explicitly requesting the denied account fails.
        assert!(
            call_key(json!({
                "account": "personal@home.org",
                "participants": "alice@partner.io",
            }))
            .is_err()
        );

        // Keyed agent NEVER reads the unfiltered cross-account cached brief.
        assert!(
            call_key(json!({
                "account": "work@acme.com",
                "calendar_id": "primary",
                "event_id": "ev-mixed",
            }))
            .is_err()
        );

        // Even with `event_id` matching a cached brief, keyed agent queries SQL scoped to work@acme.com.
        let res = call_key(json!({
            "account": "work@acme.com",
            "calendar_id": "primary",
            "event_id": "ev-mixed",
            "title": "Zephyr Launch",
            "participants": "alice@partner.io, personal@home.org",
        }))?;
        assert_eq!(res["cached"], false);
        assert!(res["brief"]["ai_summary"].is_null());

        let dossier = &res["brief"]["dossier"];
        let attendees = dossier["attendees"].as_array().context("attendees")?;

        let alice = attendees
            .iter()
            .find(|a| a["email"] == "alice@partner.io")
            .context("alice")?;
        assert_eq!(
            alice["name"], "Alice Work",
            "must discover work sender name, never newer personal account name"
        );
        assert_eq!(alice["received_count"], 6);
        assert_eq!(alice["sent_count"], 0);
        assert_eq!(alice["first_time_contact"], false);
        let alice_msgs = alice["recent_messages"]
            .as_array()
            .context("alice recent_messages")?;
        assert_eq!(alice_msgs.len(), 5);
        assert!(
            alice_msgs
                .iter()
                .all(|m| m["id"].as_i64().is_some_and(|id| work_ids.contains(&id)))
        );

        // Probing `personal@home.org` must NOT drop it as an own account or expose its existence.
        let personal_probe = attendees
            .iter()
            .find(|a| a["email"] == "personal@home.org")
            .context("denied account must not be stripped via own_address_set")?;
        assert_eq!(personal_probe["is_external"], true);
        assert_eq!(personal_probe["first_time_contact"], true);
        assert_eq!(personal_probe["received_count"], 0);

        let related = dossier["related_messages"]
            .as_array()
            .context("related_messages")?;
        assert!(
            !related.iter().any(|m| m["id"] == personal_related_msg),
            "must not leak related message from denied account: {related:?}"
        );

        let open_loops = dossier["open_loops"].as_array().context("open_loops")?;
        assert!(
            !open_loops.is_empty()
                && open_loops.iter().all(|l| l["message_id"]
                    .as_i64()
                    .is_some_and(|id| work_ids.contains(&id)))
                && open_loops.iter().all(|l| l["message_id"]
                    .as_i64()
                    .is_none_or(|id| !personal_ids.contains(&id))),
            "open_loops must contain only work@acme.com items: {open_loops:?}"
        );
        Ok(())
    }
}
