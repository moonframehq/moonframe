//! Benchmarks for opening Reply Zero, Bulk Unsubscribe, and Meeting Brief views
//! alongside baseline Inbox and Calendar Luau view rendering.
use {
    crate::provider::{tests::*, *},
    moonmail_core::MailboxRole,
    moonmail_store::{IncomingMessage, subscriptions::extract_subscription},
    std::time::{Duration, Instant},
};

fn stats_us(mut samples: Vec<u128>) -> (u128, u128) {
    samples.sort_unstable();
    let median = samples[samples.len() / 2];
    let p95 = samples[(samples.len() * 95) / 100];
    (median, p95)
}

fn wait_for_brief(mail: &mut Mail) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while mail.meeting_brief.loading {
        anyhow::ensure!(Instant::now() < deadline, "meeting brief worker timed out");
        mail.poll_background()?;
        let _ = mail.meeting_brief.poll_brief();
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

fn wait_for_calendar(mail: &mut Mail) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let _ = mail.poll_calendar_folder()?;
        let snap = mail.snapshot()?;
        let ready = snap["calendar"]["events"]
            .as_array()
            .is_some_and(|events| !events.is_empty());
        if ready {
            return Ok(());
        }
        anyhow::ensure!(Instant::now() < deadline, "calendar worker timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn seed_feature_fixture(root: &std::path::Path) -> Result<()> {
    let blobs = FileBlobs::new(root);
    let parser = moonmail_mime::StalwartParser::default();
    let mut archive = Archive::open(root)?;
    moonmail_store::seed_demo(&mut archive, &blobs)?;

    let account = "me@example.org";
    let inbox = archive.mailbox(account, "INBOX")?;
    let sent = archive.mailbox(account, "Sent")?;
    let archive_mb = archive.mailbox(account, "Archive")?;
    archive.mailbox_server_role(inbox, Some(MailboxRole::Inbox))?;
    archive.mailbox_server_role(sent, Some(MailboxRole::Sent))?;
    archive.mailbox_server_role(archive_mb, Some(MailboxRole::Archive))?;

    let now = chrono::Utc::now().timestamp();
    // 20 Reply Zero threads (10 To Reply, 10 Awaiting Reply) plus attendee mail.
    for i in 0..10 {
        let raw = format!(
            "From: Alice Partner <alice@partner.io>\r\nTo: {account}\r\nSubject: Q4 Launch Review #{i}\r\nMessage-ID: <in-{i}@partner.io>\r\n\r\nCan you confirm the Q4 Launch Review milestone #{i}?"
        );
        archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account,
                mailbox: inbox,
                origin: &format!("rz-in-{i}"),
                epoch: 0,
                uid: None,
                seen: i % 2 == 0,
                starred: false,
                received_at: now - (i + 1) * 86_400,
                raw: raw.as_bytes(),
            },
        )?;
        let out_raw = format!(
            "From: Me <{account}>\r\nTo: Bob Client <bob{i}@client.org>\r\nSubject: Proposal follow-up #{i}\r\nMessage-ID: <out-{i}@example.org>\r\n\r\nChecking in on proposal #{i}."
        );
        archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account,
                mailbox: sent,
                origin: &format!("rz-out-{i}"),
                epoch: 0,
                uid: None,
                seen: true,
                starred: false,
                received_at: now - (i + 4) * 86_400,
                raw: out_raw.as_bytes(),
            },
        )?;
    }

    // 25 mailing-list senders x 3 messages each for Bulk Unsubscribe.
    for s in 0..25 {
        for m in 0..3 {
            let raw = format!(
                "From: Digest {s} <digest{s}@lists.example>\r\nTo: {account}\r\nSubject: Issue {m} from Digest {s}\r\nMessage-ID: <sub-{s}-{m}@lists.example>\r\nList-Id: Digest {s} <digest{s}.lists.example>\r\nList-Unsubscribe: <https://lists.example/unsub/{s}>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n\r\nNewsletter body {s}/{m}"
            );
            let id = archive.ingest(
                &parser,
                &blobs,
                IncomingMessage {
                    account,
                    mailbox: inbox,
                    origin: &format!("sub-{s}-{m}"),
                    epoch: 0,
                    uid: None,
                    seen: s % 4 == 0 && m == 0,
                    starred: false,
                    received_at: now - (s * 3 + m + 1) * 3_600,
                    raw: raw.as_bytes(),
                },
            )?;
            if let Some(sub) = extract_subscription(
                raw.as_bytes(),
                &format!("Digest {s}"),
                &format!("digest{s}@lists.example"),
            ) {
                archive.record_message_subscription(id, &sub)?;
            }
        }
    }
    Ok(())
}

#[test]
fn feature_views_and_meeting_brief_selection_stay_fast() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cal_dir = tempfile::tempdir()?;
    seed_feature_fixture(root.path())?;

    let ics = concat!(
        "BEGIN:VCALENDAR\r\n",
        "VERSION:2.0\r\n",
        "PRODID:-//Moonmail//Perf//EN\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:perf-meeting-1@example.org\r\n",
        "DTSTAMP:20261120T090000Z\r\n",
        "DTSTART:20261125T140000Z\r\n",
        "DTEND:20261125T150000Z\r\n",
        "SUMMARY:Q4 Launch Review\r\n",
        "LOCATION:Zoom Room 4\r\n",
        "DESCRIPTION:Review Q4 launch milestones and open loops.\r\n",
        "ATTENDEE;CN=Alice Partner;PARTSTAT=ACCEPTED:mailto:alice@partner.io\r\n",
        "ATTENDEE;CN=Me;PARTSTAT=ACCEPTED:mailto:me@example.org\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n",
    );
    std::fs::write(cal_dir.path().join("meetings.ics"), ics)?;

    let mut mail = Mail::new(root.path().to_owned(), true);
    mail.initialize()?;
    mail.handle(data(json!({
        "action": "calendar_attach",
        "paths": [cal_dir.path()],
        "anchor": "2026-11-25"
    })))?;
    wait_for_calendar(&mut mail)?;

    let mut workspace = ui_workspace()?;
    workspace.set_host("mail", data(mail.snapshot()?));
    anyhow::ensure!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );

    let iterations = 25usize;

    // 1. Baseline Inbox snapshot + Luau view render.
    let mut inbox_us = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let t = Instant::now();
        let snap = mail.snapshot()?;
        workspace.set_host("mail", data(snap));
        inbox_us.push(t.elapsed().as_micros());
    }
    anyhow::ensure!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );

    // 2. Open Reply Zero view (open + snapshot + Luau render).
    workspace.send("shell", "shell", "reply-zero".into());
    mail.handle(data(json!({"action": "reply_zero_open"})))?;
    workspace.set_host("mail", data(mail.snapshot()?));
    let mut rz_open_us = Vec::with_capacity(iterations);
    let mut rz_render_us = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let t_open = Instant::now();
        mail.handle(data(json!({"action": "reply_zero_open"})))?;
        rz_open_us.push(t_open.elapsed().as_micros());

        let t_render = Instant::now();
        let snap = mail.snapshot()?;
        workspace.set_host("mail", data(snap));
        rz_render_us.push(t_render.elapsed().as_micros());
    }
    anyhow::ensure!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );

    // 3. Open Bulk Unsubscribe view (refresh + snapshot + Luau render).
    workspace.send("shell", "shell", "lists".into());
    workspace.send(
        "shell",
        "shell",
        data(json!({"lists_tab": "subscriptions"})),
    );
    mail.handle(data(json!({"action": "subscriptions_refresh"})))?;
    workspace.set_host("mail", data(mail.snapshot()?));
    let mut sub_refresh_us = Vec::with_capacity(iterations);
    let mut sub_render_us = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let t_ref = Instant::now();
        mail.handle(data(json!({"action": "subscriptions_refresh"})))?;
        sub_refresh_us.push(t_ref.elapsed().as_micros());

        let t_render = Instant::now();
        let snap = mail.snapshot()?;
        workspace.set_host("mail", data(snap));
        sub_render_us.push(t_render.elapsed().as_micros());
    }
    anyhow::ensure!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );

    // 4. Select a Calendar meeting & load/render Meeting Brief.
    workspace.send("shell", "shell", "calendars".into());
    let cal_snap = mail.snapshot()?;
    let rev = cal_snap["calendar"]["revision"]
        .as_str()
        .context("calendar revision")?;
    let event_key = format!("{rev}/1");
    workspace.set_host("mail", data(cal_snap));

    // Cold meeting-brief build (background worker).
    let cold_start = Instant::now();
    mail.handle(data(json!({
        "action": "meeting_brief_load",
        "calendar_event": event_key,
    })))?;
    let cold_dispatch_us = cold_start.elapsed().as_micros();
    wait_for_brief(&mut mail)?;
    let cold_total_us = cold_start.elapsed().as_micros();
    anyhow::ensure!(
        mail.meeting_brief.current.is_some(),
        "meeting brief failed to build: {}",
        mail.meeting_brief.error
    );

    // Warm selection (provider dispatch + warm cache hit + Luau calendar/brief render).
    workspace.send("shell", "shell", data(json!({"calendar_event": event_key})));
    let mut brief_dispatch_us = Vec::with_capacity(iterations);
    let mut brief_warm_total_us = Vec::with_capacity(iterations);
    let mut brief_render_us = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let d = Instant::now();
        mail.handle(data(json!({
            "action": "meeting_brief_load",
            "calendar_event": event_key,
        })))?;
        brief_dispatch_us.push(d.elapsed().as_micros());
        wait_for_brief(&mut mail)?;
        brief_warm_total_us.push(d.elapsed().as_micros());

        let r = Instant::now();
        let snap = mail.snapshot()?;
        workspace.set_host("mail", data(snap));
        brief_render_us.push(r.elapsed().as_micros());
    }
    anyhow::ensure!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );

    let (inbox_med, inbox_p95) = stats_us(inbox_us);
    let (rz_o_med, rz_o_p95) = stats_us(rz_open_us);
    let (rz_r_med, rz_r_p95) = stats_us(rz_render_us);
    let (sub_o_med, sub_o_p95) = stats_us(sub_refresh_us);
    let (sub_r_med, sub_r_p95) = stats_us(sub_render_us);
    let (disp_med, disp_p95) = stats_us(brief_dispatch_us);
    let (warm_med, warm_p95) = stats_us(brief_warm_total_us);
    let (br_med, br_p95) = stats_us(brief_render_us);

    eprintln!(
        "feature_views_bench ({iterations} runs):\n\
         - inbox_snapshot_and_luau_render: median={:.2}ms p95={:.2}ms\n\
         - reply_zero_open_provider:       median={:.2}ms p95={:.2}ms\n\
         - reply_zero_luau_render:         median={:.2}ms p95={:.2}ms\n\
         - subscriptions_refresh_provider: median={:.2}ms p95={:.2}ms\n\
         - subscriptions_luau_render:      median={:.2}ms p95={:.2}ms\n\
         - meeting_brief_cold:             dispatch={:.2}ms total={:.2}ms\n\
         - meeting_brief_warm_select:      dispatch_med={:.2}ms dispatch_p95={:.2}ms total_med={:.2}ms total_p95={:.2}ms\n\
         - meeting_brief_calendar_render:  median={:.2}ms p95={:.2}ms",
        inbox_med as f64 / 1000.0,
        inbox_p95 as f64 / 1000.0,
        rz_o_med as f64 / 1000.0,
        rz_o_p95 as f64 / 1000.0,
        rz_r_med as f64 / 1000.0,
        rz_r_p95 as f64 / 1000.0,
        sub_o_med as f64 / 1000.0,
        sub_o_p95 as f64 / 1000.0,
        sub_r_med as f64 / 1000.0,
        sub_r_p95 as f64 / 1000.0,
        cold_dispatch_us as f64 / 1000.0,
        cold_total_us as f64 / 1000.0,
        disp_med as f64 / 1000.0,
        disp_p95 as f64 / 1000.0,
        warm_med as f64 / 1000.0,
        warm_p95 as f64 / 1000.0,
        br_med as f64 / 1000.0,
        br_p95 as f64 / 1000.0,
    );

    // Non-blocking provider dispatch for selecting a meeting must stay fast even in debug.
    anyhow::ensure!(
        disp_p95 < 50_000,
        "meeting_brief_load dispatch p95 was {:.2}ms (budget < 50ms debug)",
        disp_p95 as f64 / 1000.0
    );
    Ok(())
}
