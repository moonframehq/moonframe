//! Reading Meeting Briefs: cached dossiers or live Tier 1 dossier assembly.

use {
    super::*,
    moonmail_store::meeting_briefs::{
        BriefParticipantInput, MeetingBrief, MeetingDossier, MeetingDossierInput, now_unix,
    },
    std::collections::HashMap,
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

    let restricted = !access.allows_all_known(root, &archive, Capability::Read)?;
    let own_addresses = readable_own_addresses(root, access, account);

    let cached = if !event_id.is_empty() && !account.is_empty() && !calendar_id.is_empty() {
        archive.load_meeting_brief(account, calendar_id, event_id)?
    } else {
        None
    };

    if let Some(mut brief) = cached.clone()
        && cache_matches_request(
            &archive,
            &brief,
            title,
            &parsed_participants,
            &own_addresses,
        )
    {
        if restricted {
            // Cached summaries may reflect accounts this agent cannot read.
            brief.ai_summary = None;
            filter_dossier_readable(&archive, access, &mut brief.dossier, &parsed_participants)?;
            brief.last_mail_id = brief.dossier.last_mail_id;
        }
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

    let mut dossier = archive.build_meeting_dossier(&input)?;
    if restricted {
        filter_dossier_readable(&archive, access, &mut dossier, &input.participants)?;
    }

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
    requested_participants: &[BriefParticipantInput],
    own_addresses: &[String],
) -> bool {
    if !title.is_empty() && cached.dossier.event_title != title {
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
        .latest_mail_id_for_addresses(&check_emails)
        .unwrap_or(cached.last_mail_id);
    latest_id <= cached.last_mail_id
}

fn is_message_readable(archive: &Archive, access: &AccessContext, id: i64) -> bool {
    if id <= 0 {
        return false;
    }
    archive
        .message_account(MessageId(id as u64))
        .is_ok_and(|acct| access.allows(&acct, Capability::Read))
}

fn filter_dossier_readable(
    archive: &Archive,
    access: &AccessContext,
    dossier: &mut MeetingDossier,
    inputs: &[BriefParticipantInput],
) -> Result<()> {
    if access.agent().is_none() {
        return Ok(());
    }
    let input_names: HashMap<String, &str> = inputs
        .iter()
        .map(|p| (p.email.trim().to_ascii_lowercase(), p.name.trim()))
        .collect();

    let mut max_mail_id = 0i64;
    for attendee in &mut dossier.attendees {
        attendee
            .recent_messages
            .retain(|msg| is_message_readable(archive, access, msg.id));
        let mut sent = 0u64;
        let mut received = 0u64;
        let mut last_at: Option<i64> = None;
        for msg in &attendee.recent_messages {
            if msg.id > max_mail_id {
                max_mail_id = msg.id;
            }
            if msg.outbound {
                sent += 1;
            } else {
                received += 1;
            }
            last_at = Some(last_at.map_or(msg.date, |cur| cur.max(msg.date)));
        }
        attendee.sent_count = sent;
        attendee.received_count = received;
        attendee.last_contact_at = last_at;
        attendee.first_time_contact = attendee.recent_messages.is_empty();
        if attendee.first_time_contact {
            let key = attendee.email.trim().to_ascii_lowercase();
            let supplied = input_names.get(&key).copied().unwrap_or("");
            attendee.name = supplied.to_owned();
        }
    }

    dossier
        .related_messages
        .retain(|msg| is_message_readable(archive, access, msg.id));
    for msg in &dossier.related_messages {
        if msg.id > max_mail_id {
            max_mail_id = msg.id;
        }
    }
    dossier
        .open_loops
        .retain(|item| is_message_readable(archive, access, item.message_id));
    dossier.last_mail_id = max_mail_id;
    Ok(())
}

#[cfg(test)]
mod tests {
    use {
        crate::agent::{
            access::AgentAuth,
            tools::{call, call_with_auth},
        },
        anyhow::{Context, Result},
        moonmail_mime::StalwartParser,
        moonmail_store::{
            AgentPreset, Archive, FileBlobs, IncomingMessage,
            meeting_briefs::{MeetingBrief, MeetingDossierInput, now_unix},
        },
        serde_json::{Value, json},
        std::path::Path,
    };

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
    fn meeting_brief_tool_returns_fresh_cached_brief_and_rebuilds_when_stale() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path().join("blobs"));
        let mut archive = Archive::open(dir.path())?;
        let inbox = archive.mailbox("me@acme.com", "INBOX")?;
        let now = now_unix();

        ingest(
            &mut archive,
            &blobs,
            "me@acme.com",
            inbox,
            "c1",
            "alice@partner.io",
            "me@acme.com",
            "Q4 agenda",
            now - 3_600,
        )?;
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
        archive.save_meeting_brief(&MeetingBrief {
            last_mail_id: dossier.last_mail_id,
            dossier,
            ai_summary: Some("Cached executive summary.".into()),
            generated_at: now - 60,
        })?;
        drop(archive);

        // Loads cached brief without requiring `participants`.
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
    fn meeting_brief_tool_enforces_per_account_read_filtering() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path().join("blobs"));
        let mut archive = Archive::open(dir.path())?;
        let work_inbox = archive.mailbox("work@acme.com", "INBOX")?;
        let personal_inbox = archive.mailbox("personal@home.org", "INBOX")?;
        let now = now_unix();

        let work_msg = ingest(
            &mut archive,
            &blobs,
            "work@acme.com",
            work_inbox,
            "w1",
            "alice@partner.io",
            "work@acme.com",
            "Work roadmap",
            now - 7_200,
        )?;
        let personal_alice_msg = ingest(
            &mut archive,
            &blobs,
            "personal@home.org",
            personal_inbox,
            "p1",
            "Alice Personal <alice@partner.io>",
            "personal@home.org",
            "Private dinner plans?",
            now - 3_600,
        )?;
        let _personal_only_msg = ingest(
            &mut archive,
            &blobs,
            "personal@home.org",
            personal_inbox,
            "p2",
            "Doctor Bob <secret@clinic.org>",
            "personal@home.org",
            "Private medical results?",
            now - 1_800,
        )?;
        let personal_related_msg = ingest(
            &mut archive,
            &blobs,
            "personal@home.org",
            personal_inbox,
            "p3",
            "bank@home.org",
            "personal@home.org",
            "Zephyr mortgage approval",
            now - 900,
        )?;
        archive.rebuild_reply_threads()?;

        // Save a cached brief on work@acme.com that contains cross-account data + ai_summary.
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
            generated_at: now - 60,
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

        // Live dossier assembly filters out every message, count, name, related email, and open loop from personal@home.org.
        let res = call_key(json!({
            "account": "work@acme.com",
            "title": "Zephyr Launch",
            "participants": "alice@partner.io, secret@clinic.org",
        }))?;
        let dossier = &res["brief"]["dossier"];
        let attendees = dossier["attendees"].as_array().context("attendees")?;

        let alice = attendees
            .iter()
            .find(|a| a["email"] == "alice@partner.io")
            .context("alice")?;
        let alice_msgs = alice["recent_messages"]
            .as_array()
            .context("alice recent_messages")?;
        assert_eq!(alice_msgs.len(), 1);
        assert_eq!(alice_msgs[0]["id"], work_msg);
        assert_eq!(alice["received_count"], 1);
        assert_eq!(alice["sent_count"], 0);

        let secret = attendees
            .iter()
            .find(|a| a["email"] == "secret@clinic.org")
            .context("secret")?;
        assert_eq!(secret["first_time_contact"], true);
        assert_eq!(secret["received_count"], 0);
        assert_eq!(secret["sent_count"], 0);
        assert!(secret["last_contact_at"].is_null());
        assert_eq!(secret["name"], "");
        assert_eq!(secret["recent_messages"].as_array().map(Vec::len), Some(0));

        let related = dossier["related_messages"]
            .as_array()
            .context("related_messages")?;
        assert!(
            !related.iter().any(|m| m["id"] == personal_related_msg),
            "must not leak related message from denied account: {related:?}"
        );

        let open_loops = dossier["open_loops"].as_array().context("open_loops")?;
        assert!(
            !open_loops
                .iter()
                .any(|l| l["message_id"] == personal_alice_msg),
            "must not leak open loop from denied account: {open_loops:?}"
        );
        assert_eq!(res["brief"]["last_mail_id"], work_msg);

        // Cached brief loaded by restricted agent strips ai_summary and personal@home.org messages.
        let cached_res = call_key(json!({
            "account": "work@acme.com",
            "calendar_id": "primary",
            "event_id": "ev-mixed",
        }))?;
        assert_eq!(cached_res["cached"], true);
        assert!(
            cached_res["brief"]["ai_summary"].is_null(),
            "restricted agent must not receive unfiltered cached ai_summary"
        );
        let cached_alice_msgs = cached_res["brief"]["dossier"]["attendees"][0]["recent_messages"]
            .as_array()
            .context("cached alice msgs")?;
        assert_eq!(cached_alice_msgs.len(), 1);
        assert_eq!(cached_alice_msgs[0]["id"], work_msg);
        assert!(
            !cached_res["brief"]["dossier"]["related_messages"]
                .as_array()
                .context("cached related")?
                .iter()
                .any(|m| m["id"] == personal_related_msg)
        );
        Ok(())
    }
}
