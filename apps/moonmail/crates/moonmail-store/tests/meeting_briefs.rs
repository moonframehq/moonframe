use {
    moonmail_core::MessageId,
    moonmail_mime::StalwartParser,
    moonmail_store::{
        Archive, FileBlobs, IncomingMessage,
        meeting_briefs::{
            BriefParticipantInput, MeetingBrief, MeetingBriefSettings, MeetingDossierInput,
            classify_participants, is_public_email_domain, now_unix, occurrence_event_id,
        },
    },
    tempfile::{TempDir, tempdir},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    _dir: TempDir,
    archive: Archive,
    blobs: FileBlobs,
}

impl Fixture {
    fn open() -> Result<Self, Box<dyn std::error::Error>> {
        let dir = tempdir()?;
        let archive = Archive::open(dir.path())?;
        let blobs = FileBlobs::new(dir.path().join("blobs"));
        Ok(Self {
            _dir: dir,
            archive,
            blobs,
        })
    }

    fn add_for(
        &mut self,
        account: &str,
        mbox: i64,
        id: &str,
        hdr: (&str, &str, &str),
        ts: i64,
        seen: bool,
    ) -> Result<i64, Box<dyn std::error::Error>> {
        let (from, to, subject) = hdr;
        let raw = format!(
            "From: {from}\r\nTo: {to}\r\nSubject: {subject}\r\nMessage-ID: <{id}@test>\r\n\r\nBody.\r\n"
        );
        let msg_id = self.archive.ingest(
            &StalwartParser::default(),
            &self.blobs,
            IncomingMessage {
                account,
                mailbox: mbox,
                origin: id,
                epoch: 1,
                uid: None,
                seen,
                starred: false,
                received_at: ts,
                raw: raw.as_bytes(),
            },
        )?;
        Ok(msg_id.0 as i64)
    }

    fn add(
        &mut self,
        mbox: i64,
        id: &str,
        hdr: (&str, &str, &str),
        ts: i64,
        seen: bool,
    ) -> Result<i64, Box<dyn std::error::Error>> {
        self.add_for("me@acme.com", mbox, id, hdr, ts, seen)
    }
}

fn participant(
    email: &str,
    name: &str,
    is_organizer: bool,
    is_resource: bool,
) -> BriefParticipantInput {
    BriefParticipantInput {
        email: email.into(),
        name: name.into(),
        rsvp_status: "accepted".into(),
        is_organizer,
        is_resource,
    }
}

#[test]
fn public_domains_and_participant_classification_split_external_internal_and_drop_resources() {
    for domain in ["gmail.com", "GMAIL.COM", "proton.me", "hey.com"] {
        assert!(is_public_email_domain(domain));
    }
    assert!(!is_public_email_domain("acme.com"));
    assert!(!is_public_email_domain(""));

    let classified = classify_participants(
        &["me@acme.com".into()],
        &[
            participant("me@acme.com", "Me", false, false),
            participant("bob@acme.com", "Bob", false, false),
            participant("alice@partner.io", "Alice", true, false),
            participant("carol@gmail.com", "Carol", false, false),
            participant("room@acme.com", "Boardroom", false, true),
        ],
    );
    assert_eq!(classified.internal.len(), 1);
    assert_eq!(classified.internal[0].email, "bob@acme.com");
    assert_eq!(classified.external.len(), 2);
    assert_eq!(classified.external[0].email, "alice@partner.io");
    assert_eq!(classified.external[1].email, "carol@gmail.com");

    let consumer = classify_participants(
        &["me@gmail.com".into()],
        &[
            participant("me@gmail.com", "Me", false, false),
            participant("friend@gmail.com", "Friend", false, false),
        ],
    );
    assert!(consumer.internal.is_empty());
    assert_eq!(consumer.external.len(), 1);
    assert_eq!(consumer.external[0].email, "friend@gmail.com");
}

#[test]
fn dossier_assembles_correspondence_excludes_junk_trash_and_finds_related_mail() -> TestResult {
    let mut f = Fixture::open()?;
    let inbox = f.archive.mailbox("me@acme.com", "INBOX")?;
    let sent = f.archive.mailbox("me@acme.com", "Sent")?;
    let junk = f.archive.mailbox("me@acme.com", "Junk")?;
    let trash = f.archive.mailbox("me@acme.com", "Trash")?;
    let ts = 1_760_000_000i64;

    let me = "me@acme.com";
    let alice = "alice@partner.io";
    let m1 = f.add(
        inbox,
        "m1",
        ("Alice Chen <alice@partner.io>", me, "Redlines"),
        ts - 86_400 * 3,
        false,
    )?;
    let m2 = f.add(sent, "m2", (me, alice, "Re: Redlines"), ts - 86_400, true)?;
    let _ = f.add(junk, "m3", (alice, me, "Spam"), ts - 100, false)?;
    let _ = f.add(trash, "m4", (alice, me, "Deleted"), ts - 50, true)?;
    let m5 = f.add(
        inbox,
        "m5",
        ("legal@acme.com", me, "Apollo renewal"),
        ts - 86_400 * 5,
        true,
    )?;
    let _ = f.add(
        inbox,
        "m6",
        ("legal@acme.com", me, "Apollo renewal 2024"),
        ts - 86_400 * 90,
        true,
    )?;

    let input = MeetingDossierInput {
        account: me.into(),
        calendar_id: "primary".into(),
        event_id: "ev-1".into(),
        event_etag: "\"v1\"".into(),
        event_title: "Apollo Renewal Call".into(),
        event_start: "2025-10-09 10:00 UTC".into(),
        event_start_unix: Some(ts),
        participants: vec![
            participant(me, "Me", false, false),
            participant(alice, "", true, false),
            participant("firsttimer@other.io", "New Person", false, false),
            participant("bob@acme.com", "Bob", false, false),
            participant("room@acme.com", "Room A", false, true),
        ],
        own_addresses: vec![me.into()],
        ..Default::default()
    };

    let dossier = f.archive.build_meeting_dossier(&input)?;
    assert_eq!(dossier.attendees.len(), 3);
    let alice = &dossier.attendees[0];
    assert_eq!(alice.email, "alice@partner.io");
    assert!(alice.is_external);
    assert_eq!(alice.name, "Alice Chen");
    assert_eq!((alice.sent_count, alice.received_count), (1, 1));
    assert!(!alice.first_time_contact);
    assert_eq!(alice.recent_messages.len(), 2);
    assert_eq!(alice.recent_messages[0].id, m2);
    assert!(alice.recent_messages[0].outbound);
    assert_eq!(alice.recent_messages[1].id, m1);
    assert!(alice.recent_messages[1].unread);

    assert!(dossier.attendees[1].first_time_contact);
    assert!(!dossier.attendees[2].is_external);
    assert_eq!(dossier.related_messages.len(), 1);
    assert_eq!(dossier.related_messages[0].id, m5);
    assert_eq!(dossier.last_mail_id, m5.max(m2));
    Ok(())
}

#[test]
fn cache_crud_invalidation_and_settings_roundtrip() -> TestResult {
    let mut f = Fixture::open()?;
    let inbox = f.archive.mailbox("me@acme.com", "INBOX")?;

    assert_eq!(
        f.archive.meeting_brief_settings()?,
        MeetingBriefSettings::default()
    );
    let updated = MeetingBriefSettings {
        enabled: false,
        lead_minutes: 90,
        external_only: false,
    };
    f.archive.save_meeting_brief_settings(&updated)?;
    assert_eq!(f.archive.meeting_brief_settings()?, updated);

    let m1 = f.add(
        inbox,
        "c1",
        ("alice@partner.io", "me@acme.com", "Prep"),
        1_760_000_000,
        true,
    )?;
    let dossier = f.archive.build_meeting_dossier(&MeetingDossierInput {
        account: "me@acme.com".into(),
        calendar_id: "cal".into(),
        event_id: "ev-cache".into(),
        event_etag: "\"v1\"".into(),
        event_title: "Sync".into(),
        event_start: "2025-10-09 10:00 UTC".into(),
        event_start_unix: Some(1_760_000_500),
        participants: vec![participant("alice@partner.io", "Alice", true, false)],
        own_addresses: vec!["me@acme.com".into()],
        ..Default::default()
    })?;
    let brief = MeetingBrief {
        last_mail_id: dossier.last_mail_id,
        dossier,
        ai_summary: None,
        generated_at: 1_760_000_100,
    };
    f.archive.save_meeting_brief(&brief)?;
    let loaded = f
        .archive
        .load_meeting_brief("me@acme.com", "cal", "ev-cache")?
        .ok_or("missing brief")?;
    assert_eq!(loaded, brief);
    assert_eq!(loaded.last_mail_id, m1);

    assert!(f.archive.save_meeting_brief_summary(
        "me@acme.com",
        "cal",
        "ev-cache",
        Some("Confirm timeline.")
    )?);
    let with_summary = f
        .archive
        .load_meeting_brief("me@acme.com", "cal", "ev-cache")?
        .ok_or("missing brief")?;
    assert_eq!(
        with_summary.ai_summary.as_deref(),
        Some("Confirm timeline.")
    );

    assert_eq!(
        f.archive
            .latest_mail_id_for_addresses(&["alice@partner.io".into()])?,
        m1
    );
    let m2 = f.add(
        inbox,
        "c2",
        ("alice@partner.io", "me@acme.com", "Agenda"),
        1_760_000_200,
        false,
    )?;
    assert_eq!(
        f.archive
            .latest_mail_id_for_addresses(&["alice@partner.io".into()])?,
        m2
    );
    assert!(m2 > with_summary.last_mail_id);
    Ok(())
}

#[test]
fn scoped_dossier_isolates_names_counts_and_own_accounts_in_sql() -> TestResult {
    let mut f = Fixture::open()?;
    let work_inbox = f.archive.mailbox("work@acme.com", "INBOX")?;
    let personal_inbox = f.archive.mailbox("personal@home.org", "INBOX")?;
    let now = now_unix();

    // 6 older work emails from "Alice Work"
    let mut work_ids = Vec::new();
    for i in 0..6 {
        let id = f.add_for(
            "work@acme.com",
            work_inbox,
            &format!("w{i}"),
            (
                "Alice Work <alice@partner.io>",
                "work@acme.com",
                &format!("Work topic {i}?"),
            ),
            now - 10_000 + i * 100,
            false,
        )?;
        work_ids.push(id);
    }
    // 6 newer personal emails from "Alice Personal"
    for i in 0..6 {
        f.add_for(
            "personal@home.org",
            personal_inbox,
            &format!("p{i}"),
            (
                "Alice Personal <alice@partner.io>",
                "personal@home.org",
                &format!("Personal topic {i}?"),
            ),
            now - 1_000 + i * 100,
            false,
        )?;
    }
    f.archive.rebuild_reply_threads()?;

    let allowed = vec!["work@acme.com".to_owned()];
    let dossier = f.archive.build_meeting_dossier_for_accounts(
        &MeetingDossierInput {
            account: "work@acme.com".into(),
            calendar_id: "primary".into(),
            event_id: "ev-scoped".into(),
            event_title: "Work Sync".into(),
            participants: vec![
                participant("alice@partner.io", "", false, false),
                // Probing whether `personal@home.org` belongs to the archive must NOT drop it as an own account.
                participant("personal@home.org", "", false, false),
            ],
            own_addresses: vec!["work@acme.com".into()],
            ..Default::default()
        },
        Some(&allowed),
    )?;

    let alice = dossier
        .attendees
        .iter()
        .find(|a| a.email == "alice@partner.io")
        .ok_or("missing alice")?;
    assert_eq!(alice.name, "Alice Work");
    assert_eq!(alice.received_count, 6);
    assert_eq!(alice.sent_count, 0);
    assert!(!alice.first_time_contact);
    assert_eq!(alice.recent_messages.len(), 5);
    assert!(
        alice
            .recent_messages
            .iter()
            .all(|m| work_ids.contains(&m.id))
    );

    // `personal@home.org` stays listed as an external first-time contact (not dropped as own).
    let probe = dossier
        .attendees
        .iter()
        .find(|a| a.email == "personal@home.org")
        .ok_or("denied account must not be stripped as an own address")?;
    assert!(probe.is_external);
    assert!(probe.first_time_contact);
    assert_eq!(probe.received_count, 0);

    // Open loops contain ONLY work@acme.com threads.
    assert!(!dossier.open_loops.is_empty());
    assert!(
        dossier
            .open_loops
            .iter()
            .all(|l| work_ids.contains(&l.message_id))
    );
    Ok(())
}

#[test]
fn refresh_live_state_updates_completed_open_loops_and_unread_flags() -> TestResult {
    let mut f = Fixture::open()?;
    let inbox = f.archive.mailbox("me@acme.com", "INBOX")?;
    let now = now_unix();

    let msg_id = f.add(
        inbox,
        "loop1",
        ("Alice <alice@partner.io>", "me@acme.com", "Need contract?"),
        now - 1_800,
        false,
    )?;
    f.archive.rebuild_reply_threads()?;

    let dossier = f.archive.build_meeting_dossier(&MeetingDossierInput {
        account: "me@acme.com".into(),
        calendar_id: "cal".into(),
        event_id: "ev-live".into(),
        event_etag: "\"v1\"".into(),
        event_title: "Contract Review".into(),
        event_start: "2026-10-10 10:00 UTC".into(),
        event_start_unix: Some(now),
        participants: vec![participant("alice@partner.io", "Alice", true, false)],
        own_addresses: vec!["me@acme.com".into()],
        ..Default::default()
    })?;
    assert_eq!(dossier.open_loops.len(), 1);
    assert!(dossier.attendees[0].recent_messages[0].unread);

    let brief = MeetingBrief {
        last_mail_id: dossier.last_mail_id,
        dossier,
        ai_summary: Some("Saved summary".into()),
        generated_at: now - 60,
    };
    f.archive.save_meeting_brief(&brief)?;

    // Mark the Reply Zero thread done AND mark the message seen.
    let item = f
        .archive
        .reply_zero_for_message(MessageId(msg_id as u64), now)?
        .ok_or("missing reply_zero item")?;
    assert!(
        f.archive
            .mark_reply_thread_done(&item.account, &item.thread_ref)?
    );
    f.archive
        .set_seen_for_ids(&[MessageId(msg_id as u64)], true)?;

    let mut loaded = f
        .archive
        .load_meeting_brief_occurrence("me@acme.com", "cal", "ev-live", "", "2026-10-10 10:00 UTC")?
        .ok_or("missing cached brief")?;
    f.archive.refresh_meeting_brief_live_state(&mut loaded)?;

    assert!(
        loaded.dossier.open_loops.is_empty(),
        "completed Reply Zero task must disappear from cached brief"
    );
    assert!(
        !loaded.dossier.attendees[0].recent_messages[0].unread,
        "unread flag must reflect live seen state"
    );
    assert_eq!(loaded.ai_summary.as_deref(), Some("Saved summary"));
    Ok(())
}

#[test]
fn recurring_event_occurrences_cache_and_load_separately() -> TestResult {
    let mut f = Fixture::open()?;
    let inbox = f.archive.mailbox("me@acme.com", "INBOX")?;

    let oct_ts = 1_791_626_400i64; // 2026-10-10 10:00 UTC
    let dec_ts = 1_796_896_800i64; // 2026-12-10 10:00 UTC
    let m_oct = f.add(
        inbox,
        "oct1",
        ("ops@acme.com", "me@acme.com", "Zephyr October milestone"),
        oct_ts - 86_400 * 2,
        true,
    )?;
    let m_dec = f.add(
        inbox,
        "dec1",
        ("ops@acme.com", "me@acme.com", "Zephyr December milestone"),
        dec_ts - 86_400 * 2,
        true,
    )?;

    let oct_dossier = f.archive.build_meeting_dossier(&MeetingDossierInput {
        account: "me@acme.com".into(),
        calendar_id: "primary".into(),
        event_id: "weekly-zephyr".into(),
        recurrence_id: "20261010T100000Z".into(),
        event_etag: "\"shared-etag\"".into(),
        event_title: "Zephyr Milestone".into(),
        event_start: "2026-10-10 10:00 UTC".into(),
        event_start_unix: Some(oct_ts),
        participants: vec![participant("alice@partner.io", "Alice", false, false)],
        own_addresses: vec!["me@acme.com".into()],
        ..Default::default()
    })?;
    let dec_dossier = f.archive.build_meeting_dossier(&MeetingDossierInput {
        account: "me@acme.com".into(),
        calendar_id: "primary".into(),
        event_id: "weekly-zephyr".into(),
        recurrence_id: "20261210T100000Z".into(),
        event_etag: "\"shared-etag\"".into(),
        event_title: "Zephyr Milestone".into(),
        event_start: "2026-12-10 10:00 UTC".into(),
        event_start_unix: Some(dec_ts),
        participants: vec![participant("alice@partner.io", "Alice", false, false)],
        own_addresses: vec!["me@acme.com".into()],
        ..Default::default()
    })?;

    assert_ne!(oct_dossier.occurrence_key(), dec_dossier.occurrence_key());
    assert_eq!(
        occurrence_event_id("weekly-zephyr", "20261010T100000Z", "2026-10-10 10:00 UTC"),
        "weekly-zephyr::20261010T100000Z"
    );

    f.archive.save_meeting_brief(&MeetingBrief {
        last_mail_id: oct_dossier.last_mail_id,
        dossier: oct_dossier,
        ai_summary: Some("October brief".into()),
        generated_at: oct_ts,
    })?;
    f.archive.save_meeting_brief(&MeetingBrief {
        last_mail_id: dec_dossier.last_mail_id,
        dossier: dec_dossier,
        ai_summary: Some("December brief".into()),
        generated_at: dec_ts,
    })?;

    let loaded_oct = f
        .archive
        .load_meeting_brief_occurrence(
            "me@acme.com",
            "primary",
            "weekly-zephyr",
            "20261010T100000Z",
            "2026-10-10 10:00 UTC",
        )?
        .ok_or("missing oct brief")?;
    let loaded_dec = f
        .archive
        .load_meeting_brief_occurrence(
            "me@acme.com",
            "primary",
            "weekly-zephyr",
            "20261210T100000Z",
            "2026-12-10 10:00 UTC",
        )?
        .ok_or("missing dec brief")?;

    assert_eq!(loaded_oct.dossier.event_start, "2026-10-10 10:00 UTC");
    assert_eq!(loaded_oct.ai_summary.as_deref(), Some("October brief"));
    assert_eq!(loaded_oct.dossier.related_messages.len(), 1);
    assert_eq!(loaded_oct.dossier.related_messages[0].id, m_oct);

    assert_eq!(loaded_dec.dossier.event_start, "2026-12-10 10:00 UTC");
    assert_eq!(loaded_dec.ai_summary.as_deref(), Some("December brief"));
    assert_eq!(loaded_dec.dossier.related_messages.len(), 1);
    assert_eq!(loaded_dec.dossier.related_messages[0].id, m_dec);

    // Ambiguous bare lookup without recurrence_id/event_start returns None when multiple occurrences exist.
    assert!(
        f.archive
            .load_meeting_brief("me@acme.com", "primary", "weekly-zephyr")?
            .is_none()
    );
    Ok(())
}
