mod reply_zero {
    use {
        moonmail_core::{MailQuery, MailRepository, MailboxRole, MessageId},
        moonmail_mime::StalwartParser,
        moonmail_search::{SqliteIndex, parse_query},
        moonmail_store::{
            Archive, FileBlobs, Identity, IncomingMessage,
            reply_zero::{
                ReplySource, ReplyState, ReplyZeroCounts, ReplyZeroSettings, business_day_cutoff,
                business_days_elapsed, is_automated_sender,
            },
        },
        time::OffsetDateTime,
    };

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn utc(year: i32, month: u8, day: u8, hour: u8) -> TestResult<i64> {
        Ok(
            time::Date::from_calendar_date(year, time::Month::try_from(month)?, day)?
                .with_hms(hour, 0, 0)?
                .assume_utc()
                .unix_timestamp(),
        )
    }

    fn ingest(
        archive: &mut Archive,
        blobs: &FileBlobs,
        account: &str,
        mailbox: i64,
        origin: &str,
        date: i64,
        raw: &str,
    ) -> TestResult<MessageId> {
        Ok(archive.ingest(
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
        )?)
    }

    #[test]
    fn business_day_math_skips_weekends_and_matches_cutoff() -> TestResult {
        assert_eq!(
            business_days_elapsed(utc(2026, 1, 9, 10)?, utc(2026, 1, 9, 18)?),
            0
        );
        assert_eq!(
            business_days_elapsed(utc(2026, 1, 9, 10)?, utc(2026, 1, 10, 12)?),
            0
        );
        assert_eq!(
            business_days_elapsed(utc(2026, 1, 9, 10)?, utc(2026, 1, 11, 12)?),
            0
        );
        assert_eq!(
            business_days_elapsed(utc(2026, 1, 9, 10)?, utc(2026, 1, 12, 10)?),
            1
        );
        assert_eq!(
            business_days_elapsed(utc(2026, 1, 9, 10)?, utc(2026, 1, 15, 10)?),
            4
        );
        assert_eq!(
            business_days_elapsed(utc(2026, 1, 10, 10)?, utc(2026, 1, 12, 10)?),
            1
        );
        assert_eq!(
            business_days_elapsed(utc(2026, 1, 15, 10)?, utc(2026, 1, 12, 10)?),
            0
        );
        for day in 5..=11u8 {
            let now = utc(2026, 1, day, 14)?;
            for threshold in 1..=15u32 {
                let cutoff = business_day_cutoff(now, threshold);
                assert!(
                    business_days_elapsed(cutoff, now) >= threshold,
                    "day={day} threshold={threshold}"
                );
                assert!(
                    business_days_elapsed(cutoff + 1, now) < threshold,
                    "day={day} threshold={threshold}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn automated_sender_detection() {
        for addr in [
            "noreply@example.com",
            "No-Reply@Example.COM",
            "donotreply@service.org",
            "mailer-daemon@mx.example.net",
            "notifications@github.com",
            "bounce+123@lists.org",
        ] {
            assert!(is_automated_sender(addr), "{addr}");
        }
        assert!(!is_automated_sender("alice@example.com"));
        assert!(!is_automated_sender("not-a-bot@example.com"));
    }

    #[test]
    fn classification_dismissal_reappearance_snooze_and_exclusions() -> TestResult {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let blobs = FileBlobs::new(dir.path());
        let acc = "me@example.org";
        let inbox = archive.mailbox(acc, "INBOX")?;
        let sent = archive.mailbox(acc, "Sent")?;
        archive.mailbox_server_role(sent, Some(MailboxRole::Sent))?;
        let junk = archive.mailbox(acc, "Junk")?;
        archive.mailbox_server_role(junk, Some(MailboxRole::Junk))?;
        archive.save_identity(&Identity {
            id: "alias-1".into(),
            account: acc.into(),
            name: "Me Alias".into(),
            address: "alias@example.org".into(),
            ..Default::default()
        })?;

        let (fri, mon, thu) = (
            utc(2026, 1, 9, 10)?,
            utc(2026, 1, 12, 10)?,
            utc(2026, 1, 15, 10)?,
        );
        let m1 = ingest(
            &mut archive,
            &blobs,
            acc,
            inbox,
            "m1",
            fri,
            "Message-ID: <m1@ex>\r\nFrom: Alice <alice@client.org>\r\nTo: me@example.org\r\nSubject: Proposal\r\n\r\nReview?",
        )?;
        let m2 = ingest(
            &mut archive,
            &blobs,
            acc,
            sent,
            "m2",
            mon,
            "Message-ID: <m2@ex>\r\nFrom: alias@example.org\r\nTo: Bob <bob@partner.org>\r\nSubject: Contract\r\n\r\nSent!",
        )?;
        ingest(
            &mut archive,
            &blobs,
            acc,
            inbox,
            "m3",
            fri,
            "Message-ID: <m3@ex>\r\nFrom: noreply@alerts.org\r\nTo: me@example.org\r\nSubject: Alert\r\n\r\nBot",
        )?;
        ingest(
            &mut archive,
            &blobs,
            acc,
            inbox,
            "m4",
            fri,
            "Message-ID: <m4@ex>\r\nFrom: Carol <carol@dev.org>\r\nTo: me@example.org\r\nList-Id: <dev.lists.org>\r\nSubject: RFC\r\n\r\nList",
        )?;
        ingest(
            &mut archive,
            &blobs,
            acc,
            junk,
            "m5",
            fri,
            "Message-ID: <m5@ex>\r\nFrom: Spam <spam@bad.org>\r\nTo: me@example.org\r\nSubject: Win\r\n\r\nSpam",
        )?;
        let m_cc = ingest(
            &mut archive,
            &blobs,
            acc,
            inbox,
            "m6",
            fri,
            "Message-ID: <m6@ex>\r\nFrom: Dan <dan@team.org>\r\nTo: other@team.org\r\nCc: me@example.org\r\nSubject: FYI\r\n\r\nCC",
        )?;

        assert!(archive.rebuild_reply_threads()? >= 5);
        assert_eq!(
            archive.reply_zero_counts(thu)?,
            ReplyZeroCounts {
                to_reply: 1,
                to_reply_overdue: 1,
                awaiting_reply: 1,
                awaiting_overdue: 1,
            }
        );

        let to_reply = archive.reply_zero_list(ReplyState::ToReply, thu, 50)?;
        assert_eq!(to_reply.len(), 1);
        assert_eq!(
            (
                to_reply[0].message_id,
                to_reply[0].business_days,
                to_reply[0].overdue
            ),
            (m1, 4, true)
        );
        let m2_banner = archive
            .reply_zero_for_message(m2, thu)?
            .ok_or("expected m2 banner")?;
        assert_eq!(m2_banner.counterparty, "bob@partner.org");
        assert_eq!(
            archive
                .reply_zero_for_addresses(&["ALICE@client.org".into()], thu, 10)?
                .len(),
            1
        );

        // Snoozing hides until snoozed_until passes.
        assert!(archive.snooze_reply_thread(acc, &to_reply[0].thread_ref, thu + 3600)?);
        assert_eq!(archive.reply_zero_counts(thu)?.to_reply, 0);
        assert_eq!(archive.reply_zero_counts(thu + 3600)?.to_reply, 1);

        // Mark Done hides while no new message arrives.
        assert!(archive.mark_reply_thread_done(acc, &to_reply[0].thread_ref)?);
        archive.recompute_reply_thread(acc, m1)?;
        assert_eq!(archive.reply_zero_counts(thu + 7200)?.to_reply, 0);

        // Newer message in the same thread clears dismissal automatically.
        let m1b = ingest(
            &mut archive,
            &blobs,
            acc,
            inbox,
            "m1b",
            thu,
            "Message-ID: <m1b@ex>\r\nIn-Reply-To: <m1@ex>\r\nFrom: Alice <alice@client.org>\r\nTo: me@example.org\r\nSubject: Re: Proposal\r\n\r\nPing",
        )?;
        archive.recompute_reply_thread(acc, m1b)?;
        let after = archive.reply_zero_list(ReplyState::ToReply, thu, 50)?;
        assert_eq!(
            (after.len(), after[0].message_id, after[0].overdue),
            (1, m1b, false)
        );

        // Muting excludes the thread.
        archive.set_thread_muted(m1b, true)?;
        archive.recompute_reply_thread(acc, m1b)?;
        assert_eq!(archive.reply_zero_counts(thu)?.to_reply, 0);

        // include_cc setting toggle + validation.
        assert!(
            archive
                .save_reply_zero_settings(&ReplyZeroSettings {
                    to_reply_days: 0,
                    ..Default::default()
                })
                .is_err()
        );
        let mut settings = archive.reply_zero_settings()?;
        settings.include_cc = true;
        archive.save_reply_zero_settings(&settings)?;
        archive.recompute_reply_thread(acc, m_cc)?;
        let cc_list = archive.reply_zero_list(ReplyState::ToReply, thu, 50)?;
        assert_eq!((cc_list.len(), cc_list[0].message_id), (1, m_cc));

        // Manual override persists across recompute for the same latest message.
        archive.set_reply_thread_state(
            acc,
            &cc_list[0].thread_ref,
            ReplyState::AwaitingReply,
            ReplySource::Manual,
            "Waiting",
        )?;
        archive.recompute_reply_thread(acc, m_cc)?;
        let overridden = archive
            .reply_zero_for_message(m_cc, thu)?
            .ok_or("expected overridden banner")?;
        assert_eq!(
            (overridden.state, overridden.source),
            (ReplyState::AwaitingReply, ReplySource::Manual)
        );
        Ok(())
    }

    #[test]
    fn search_predicates_match_to_reply_awaiting_and_overdue() -> TestResult {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let blobs = FileBlobs::new(dir.path());
        let index = SqliteIndex::in_memory()?;
        let acc = "me@example.org";
        let inbox = archive.mailbox(acc, "INBOX")?;
        let sent = archive.mailbox(acc, "Sent")?;
        archive.mailbox_server_role(sent, Some(MailboxRole::Sent))?;
        let now = OffsetDateTime::now_utc().unix_timestamp();

        let old_in = ingest(
            &mut archive,
            &blobs,
            acc,
            inbox,
            "old-in",
            now - 10 * 86_400,
            "Message-ID: <old-in@ex>\r\nFrom: Alice <alice@client.org>\r\nTo: me@example.org\r\nSubject: Old\r\n\r\nHi?",
        )?;
        let fresh_out = ingest(
            &mut archive,
            &blobs,
            acc,
            sent,
            "fresh-out",
            now,
            "Message-ID: <fresh-out@ex>\r\nFrom: me@example.org\r\nTo: Bob <bob@partner.org>\r\nSubject: Fresh\r\n\r\nPing",
        )?;
        archive.rebuild_reply_threads()?;

        let query = MailQuery {
            search_matches: true,
            ..Default::default()
        };
        archive.prepare_predicate(&index, &parse_query("is:to-reply")?)?;
        assert_eq!(
            archive
                .page(&query, 50)?
                .rows
                .iter()
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            vec![old_in]
        );

        archive.prepare_predicate(&index, &parse_query("is:awaiting-reply")?)?;
        assert_eq!(
            archive
                .page(&query, 50)?
                .rows
                .iter()
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            vec![fresh_out]
        );

        archive.prepare_predicate(&index, &parse_query("is:overdue")?)?;
        assert_eq!(
            archive
                .page(&query, 50)?
                .rows
                .iter()
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            vec![old_in]
        );

        let banner = archive
            .reply_zero_for_message(old_in, now)?
            .ok_or("expected old_in banner")?;
        archive.mark_reply_thread_done(acc, &banner.thread_ref)?;
        assert!(archive.page(&query, 50)?.rows.is_empty());
        Ok(())
    }

    #[test]
    fn ingest_move_and_mute_incrementally_update_reply_threads() -> TestResult {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let blobs = FileBlobs::new(dir.path());
        let acc = "me@example.org";
        let inbox = archive.mailbox(acc, "INBOX")?;
        let sent = archive.mailbox(acc, "Sent")?;
        let archive_box = archive.mailbox(acc, "Archive")?;
        archive.mailbox_server_role(sent, Some(MailboxRole::Sent))?;
        archive.mailbox_server_role(archive_box, Some(MailboxRole::Archive))?;

        let t0 = utc(2026, 1, 9, 10)?;
        let t1 = utc(2026, 1, 12, 10)?;
        let now = utc(2026, 1, 15, 10)?;

        // 1. Ingest populates reply_threads automatically without rebuild_reply_threads.
        let _m_in = ingest(
            &mut archive,
            &blobs,
            acc,
            inbox,
            "inc-1",
            t0,
            "Message-ID: <inc-1@ex>\r\nFrom: Alice <alice@client.org>\r\nTo: me@example.org\r\nSubject: Status\r\n\r\nUpdate?",
        )?;
        assert_eq!(archive.reply_zero_counts(now)?.to_reply, 1);

        // 2. Sending a reply in the same thread flips it to AwaitingReply automatically.
        let m_reply = ingest(
            &mut archive,
            &blobs,
            acc,
            sent,
            "inc-1-reply",
            t1,
            "Message-ID: <inc-1-reply@ex>\r\nIn-Reply-To: <inc-1@ex>\r\nFrom: me@example.org\r\nTo: Alice <alice@client.org>\r\nSubject: Re: Status\r\n\r\nOn it!",
        )?;
        let counts = archive.reply_zero_counts(now)?;
        assert_eq!((counts.to_reply, counts.awaiting_reply), (0, 1));
        assert_eq!(
            archive
                .reply_zero_for_message(m_reply, now)?
                .ok_or("expected awaiting banner")?
                .state,
            ReplyState::AwaitingReply
        );

        // 3. Muting immediately removes from reply_threads; unmuting restores it.
        archive.set_thread_muted(m_reply, true)?;
        assert_eq!(archive.reply_zero_counts(now)?.awaiting_reply, 0);
        archive.set_thread_muted(m_reply, false)?;
        assert_eq!(archive.reply_zero_counts(now)?.awaiting_reply, 1);

        // 4. Local move out of Inbox to Archive removes ToReply immediately.
        let m_local = ingest(
            &mut archive,
            &blobs,
            acc,
            inbox,
            "inc-local",
            t0,
            "Message-ID: <inc-local@ex>\r\nFrom: Bob <bob@client.org>\r\nTo: me@example.org\r\nSubject: Local Move\r\n\r\nPing",
        )?;
        assert_eq!(archive.reply_zero_counts(now)?.to_reply, 1);
        archive.queue_moves(
            &[m_local],
            Some(inbox),
            moonmail_store::MoveTarget::Folder(archive_box),
        )?;
        assert_eq!(archive.reply_zero_counts(now)?.to_reply, 0);

        // 5. Queued remote IMAP move out of Inbox removes ToReply immediately, and cancelling restores it.
        let m_remote = archive.ingest(
            &StalwartParser::default(),
            &blobs,
            IncomingMessage {
                account: acc,
                mailbox: inbox,
                origin: "inc-remote",
                epoch: 1,
                uid: Some(42),
                seen: false,
                starred: false,
                received_at: t0,
                raw: b"Message-ID: <inc-remote@ex>\r\nFrom: Carol <carol@client.org>\r\nTo: me@example.org\r\nSubject: Remote Move\r\n\r\nPing",
            },
        )?;
        assert_eq!(archive.reply_zero_counts(now)?.to_reply, 1);
        let (_, records) = archive.queue_moves_detailed(
            &[m_remote],
            Some(inbox),
            moonmail_store::MoveTarget::Folder(archive_box),
        )?;
        assert_eq!(archive.reply_zero_counts(now)?.to_reply, 0);
        let op_id = records[0].operation_id.ok_or("expected move op id")?;
        archive.cancel_move(op_id)?;
        assert_eq!(archive.reply_zero_counts(now)?.to_reply, 1);
        Ok(())
    }
}
