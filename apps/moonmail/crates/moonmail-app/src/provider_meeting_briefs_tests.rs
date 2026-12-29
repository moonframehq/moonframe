use {
    super::*,
    moonmail_store::meeting_briefs::{MeetingDossier, OpenLoop},
    tempfile::tempdir,
};

#[test]
fn prompt_builder_formats_dossier_and_respects_24kib_cap() {
    let big_snippet = "é".repeat(10_000);
    let brief = MeetingBrief {
        dossier: MeetingDossier {
            account: "me@acme.com".into(),
            calendar_id: "primary".into(),
            event_id: "ev1".into(),
            recurrence_id: String::new(),
            event_etag: "\"v1\"".into(),
            event_title: "Apollo Renewal".into(),
            event_start: "2026-10-10 10:00 UTC".into(),
            event_end: "2026-10-10 11:00 UTC".into(),
            location: "Zoom".into(),
            notes_preview: "Discuss Q4 terms".into(),
            attendees: vec![AttendeeDossier {
                email: "alice@partner.io".into(),
                name: "Alice Chen".into(),
                is_external: true,
                is_organizer: true,
                rsvp_status: "accepted".into(),
                sent_count: 5,
                received_count: 9,
                last_contact_at: Some(1_760_000_000),
                first_time_contact: false,
                recent_messages: vec![BriefMessage {
                    id: 42,
                    subject: "Redlines".into(),
                    sender: "Alice Chen".into(),
                    date: 1_760_000_000,
                    snippet: big_snippet.clone(),
                    outbound: false,
                    unread: true,
                }],
            }],
            related_messages: vec![BriefMessage {
                id: 99,
                subject: "Apollo pricing".into(),
                sender: "Finance".into(),
                date: 1_759_900_000,
                snippet: big_snippet,
                outbound: false,
                unread: false,
            }],
            open_loops: vec![OpenLoop {
                message_id: 42,
                subject: "Redlines".into(),
                counterparty: "alice@partner.io".into(),
                state: "needs_reply".into(),
                last_at: 1_760_000_000,
            }],
            last_mail_id: 99,
        },
        ai_summary: None,
        generated_at: 1_760_000_100,
        last_mail_id: 99,
    };
    let prompt = build_ai_summary_prompt(&brief);
    assert!(prompt.len() <= MAX_AI_SUMMARY_PROMPT_BYTES);
    assert!(prompt.contains("Apollo Renewal"));
    assert!(prompt.contains("Alice Chen <alice@partner.io>"));
    assert!(prompt.contains("Suggested talking points"));
}

#[test]
fn background_brief_worker_loads_and_publishes_snapshot() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempdir()?;
    let _archive = Archive::open(dir.path())?;
    let mut state = MeetingBriefState::default();
    state.request_brief(
        dir.path().to_path_buf(),
        BriefRequest {
            account: "me@acme.com".into(),
            calendar_id: "primary".into(),
            event_id: "ev-bg".into(),
            recurrence_id: String::new(),
            event_etag: "\"1\"".into(),
            event_title: "Intro Call".into(),
            event_start: "2026-10-12 15:00 UTC".into(),
            event_end: "2026-10-12 15:30 UTC".into(),
            event_start_unix: Some(1_760_000_000),
            location: "Meet".into(),
            notes_preview: "Quick intro".into(),
            participants: vec![BriefParticipantInput {
                email: "alex@outside.org".into(),
                name: "Alex".into(),
                rsvp_status: "accepted".into(),
                is_organizer: true,
                is_resource: false,
            }],
            own_addresses: vec!["me@acme.com".into()],
            force_refresh: false,
        },
    );
    assert!(state.loading);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while state.loading && std::time::Instant::now() < deadline {
        if state.poll_brief() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!state.loading);
    assert!(state.error.is_empty(), "unexpected error: {}", state.error);
    let snap = state.snapshot(chrono::Local::now().fixed_offset());
    assert_eq!(snap["loading"], false);
    assert_eq!(snap["brief"]["event_id"], "ev-bg");
    assert_eq!(snap["brief"]["attendees"][0]["email"], "alex@outside.org");
    assert_eq!(snap["brief"]["attendees"][0]["first_time_contact"], true);
    assert!(snap["summary_prompt"].is_null());

    let prepared = state
        .prepare_summary_prompt(Some(7))
        .ok_or_else(|| anyhow::anyhow!("summary prompt prepared"))?;
    assert!(prepared.len() <= MAX_AI_SUMMARY_PROMPT_BYTES);
    assert!(prepared.contains("Intro Call"));
    let snap = state.snapshot(chrono::Local::now().fixed_offset());
    assert_eq!(snap["summary_prompt"]["n"], 1);
    assert_eq!(snap["summary_prompt"]["request_seq"], 7);
    assert_eq!(snap["summary_prompt"]["by"], "Meeting Brief");
    assert!(
        snap["summary_prompt"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("alex@outside.org"))
    );
    Ok(())
}

#[test]
fn calendar_click_auto_loads_meeting_brief_and_summarize_prefills_assistant() -> anyhow::Result<()>
{
    use {
        crate::provider::{
            Mail,
            tests::{data, ui_workspace},
        },
        anyhow::Context,
    };

    let root = tempdir()?;
    let folder = tempdir()?;
    std::fs::write(
        folder.path().join("studio.ics"),
        include_bytes!("../../../fixtures/caldav/studio.ics"),
    )?;
    let mut mail = Mail::new(root.path().to_owned(), true);
    mail.initialize()?;
    mail.handle(data(json!({
        "action": "calendar_attach",
        "paths": [folder.path()],
        "anchor": "2026-11-25"
    })))?;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while mail.calendar_slot.with(|cal| cal.view.is_none()) {
        mail.poll_calendar_folder()?;
        anyhow::ensure!(std::time::Instant::now() < until, "Calendar load timed out");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    let snap = mail.snapshot()?;
    let revision = snap["calendar"]["revision"]
        .as_str()
        .context("calendar revision")?
        .to_owned();
    let drawings_index = snap["calendar"]["events"]
        .as_array()
        .context("events")?
        .iter()
        .position(|e| e["title"] == "Drawings review")
        .context("Drawings review")?
        + 1;
    let event_key = format!("{revision}/{drawings_index}");

    let mut workspace = ui_workspace()?;
    workspace.set_host("mail", data(snap));
    workspace.send("shell", "shell", "calendars".into());
    workspace.take_outbox();

    // Clicking a calendar event automatically emits `meeting_brief_load`.
    workspace.send("shell", "shell", data(json!({"calendar_event": event_key})));
    let load_msg = workspace
        .take_outbox()
        .into_iter()
        .find(|(provider, _, msg)| {
            provider == "mail"
                && msg.get("action").and_then(Data::as_str) == Some("meeting_brief_load")
        })
        .map(|(_, _, msg)| msg)
        .context("clicking a calendar event must automatically emit meeting_brief_load")?;

    // `Mail::handle` resolves `calendar_event` and assembles the dossier in the background.
    mail.handle(load_msg)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while mail.meeting_brief.loading && std::time::Instant::now() < deadline {
        if mail.meeting_brief.poll_brief() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!mail.meeting_brief.loading);
    assert_eq!(
        mail.meeting_brief
            .current
            .as_ref()
            .map(|b| b.dossier.event_title.as_str()),
        Some("Drawings review")
    );
    workspace.set_host("mail", data(mail.snapshot()?));
    workspace.take_outbox();

    // Clicking "Summarize with Assistant" opens Assistant and stages the bounded brief prompt.
    workspace.send(
        "shell",
        "shell",
        data(json!({
            "action": "meeting_brief_summarize",
            "event_id": mail.meeting_brief.current.as_ref().map(|b| b.dossier.event_id.as_str()).unwrap_or_default(),
        })),
    );
    let summarize_msg = workspace
        .take_outbox()
        .into_iter()
        .find(|(provider, _, msg)| {
            provider == "mail"
                && msg.get("action").and_then(Data::as_str) == Some("meeting_brief_summarize")
        })
        .map(|(_, _, msg)| msg)
        .context("meeting_brief_summarize forwarded to provider:mail")?;
    mail.handle(summarize_msg)?;
    let after_summarize = mail.snapshot()?;
    let staged_text = after_summarize["meeting_brief"]["summary_prompt"]["text"]
        .as_str()
        .context("summary_prompt staged in snapshot")?;
    assert!(staged_text.len() <= MAX_AI_SUMMARY_PROMPT_BYTES);
    assert!(staged_text.contains("Drawings review"));

    workspace.set_host("mail", data(after_summarize));
    let chat_view = format!(
        "{:?}",
        workspace
            .slot("mail-agent/agent-chat#mail-assistant-1")
            .context("Missing agent-chat#mail-assistant-1")?
            .view()
            .context("Missing agent-chat view")?
            .snapshot()
            .tree
    );
    assert!(
        chat_view.contains("Prepare a concise meeting brief from the local mail dossier below.")
            && chat_view.contains("Meeting: Drawings review"),
        "Assistant composer should be pre-filled with the meeting brief prompt: {chat_view}"
    );
    let suggested_view = format!(
        "{:?}",
        workspace
            .slot("mail-agent/agent-chat#mail-assistant-1/chat-suggested#suggested-1")
            .context("Missing chat-suggested#suggested-1")?
            .view()
            .context("Missing chat-suggested view")?
            .snapshot()
            .tree
    );
    assert!(
        suggested_view.contains("Suggested by Meeting Brief"),
        "chat-suggested should attribute the prompt to Meeting Brief: {suggested_view}"
    );

    // Starting a new chat must NOT re-inject the previous brief prompt.
    workspace.send("shell", "mail-agent", "new".into());
    let fresh_view = format!(
        "{:?}",
        workspace
            .slot("mail-agent/agent-chat#mail-assistant-2")
            .context("Missing agent-chat#mail-assistant-2")?
            .view()
            .context("Missing fresh agent-chat view")?
            .snapshot()
            .tree
    );
    assert!(
        !fresh_view.contains("Prepare a concise meeting brief")
            && !fresh_view.contains("suggested-1"),
        "New chat must start clean without re-injecting old meeting brief prompt: {fresh_view}"
    );
    Ok(())
}

#[test]
fn run_brief_job_separates_recurring_occurrences_and_refreshes_live_loops() -> anyhow::Result<()> {
    use anyhow::Context;

    let dir = tempdir()?;
    let blobs = moonmail_store::FileBlobs::new(dir.path().join("blobs"));
    let mut archive = Archive::open(dir.path())?;
    let inbox = archive.mailbox("me@acme.com", "INBOX")?;
    let now = now_unix();
    let msg = archive.ingest(
        &moonmail_mime::StalwartParser::default(),
        &blobs,
        moonmail_store::IncomingMessage {
            account: "me@acme.com",
            mailbox: inbox,
            origin: "rec-loop",
            epoch: 1,
            uid: None,
            seen: false,
            starred: false,
            received_at: now - 300,
            raw: b"From: alice@partner.io\r\nTo: me@acme.com\r\nSubject: Status?\r\nMessage-ID: <rec-loop@test>\r\n\r\nHi\r\n",
        },
    )?;
    archive.rebuild_reply_threads()?;
    let make_req = |occ: &str, start: &str| BriefRequest {
        account: "me@acme.com".into(),
        calendar_id: "primary".into(),
        event_id: "series-1".into(),
        recurrence_id: occ.into(),
        event_etag: "\"same\"".into(),
        event_title: "Weekly".into(),
        event_start: start.into(),
        event_end: String::new(),
        event_start_unix: Some(now),
        location: String::new(),
        notes_preview: String::new(),
        participants: vec![BriefParticipantInput {
            email: "alice@partner.io".into(),
            name: "Alice".into(),
            rsvp_status: "accepted".into(),
            is_organizer: false,
            is_resource: false,
        }],
        own_addresses: vec!["me@acme.com".into()],
        force_refresh: false,
    };
    let b1 = run_brief_job(
        &dir.path().to_path_buf(),
        make_req("20261010T10Z", "2026-10-10 10:00 UTC"),
        None,
    )
    .map_err(anyhow::Error::msg)?;
    archive.save_meeting_brief(&b1)?;
    assert_eq!(b1.dossier.open_loops.len(), 1);
    let b2 = run_brief_job(
        &dir.path().to_path_buf(),
        make_req("20261017T10Z", "2026-10-17 10:00 UTC"),
        None,
    )
    .map_err(anyhow::Error::msg)?;
    assert_eq!(b2.dossier.event_start, "2026-10-17 10:00 UTC");
    assert_ne!(b1.dossier.occurrence_key(), b2.dossier.occurrence_key());
    let rz = archive
        .reply_zero_for_message(msg, now)?
        .context("missing reply zero item")?;
    archive.mark_reply_thread_done(&rz.account, &rz.thread_ref)?;
    let hit = run_brief_job(
        &dir.path().to_path_buf(),
        make_req("20261010T10Z", "2026-10-10 10:00 UTC"),
        None,
    )
    .map_err(anyhow::Error::msg)?;
    assert!(hit.dossier.open_loops.is_empty());
    Ok(())
}
