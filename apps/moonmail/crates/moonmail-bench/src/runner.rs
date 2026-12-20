//! Deterministic synthetic benchmark runner measuring click-select latency,
//! list-page latency, FTS5 search latency, folder-switch latency, and RSS.

use {
    anyhow::{Context, Result},
    moonmail_bench::metrics::{
        BenchMetrics, BenchReport, LatencyStats, MemorySnapshot, REPORT_SCHEMA_VERSION,
        sample_rss_mb,
    },
    moonmail_core::{
        BlobStore, IndexChange, MailQuery, MailRepository, MimeParser, SearchIndex, SortField,
    },
    moonmail_mime::StalwartParser,
    moonmail_search::SqliteIndex,
    moonmail_store::{Archive, FileBlobs, IncomingMessage, StoredMime},
    std::{path::PathBuf, time::Instant},
};

#[derive(Clone, Debug)]
pub struct RunConfig {
    pub label: String,
    pub messages: usize,
    pub clicks: usize,
    pub pages: usize,
    pub out: Option<PathBuf>,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            label: "local".to_owned(),
            messages: 2_000,
            clicks: 60,
            pages: 100,
            out: None,
        }
    }
}

pub fn execute(config: &RunConfig) -> Result<BenchReport> {
    let dir = tempfile::tempdir().context("create benchmark tempdir")?;
    let parser = StalwartParser::default();
    let blobs = FileBlobs::new(dir.path());
    let mut archive = Archive::open(dir.path()).context("open benchmark archive")?;
    let mut index =
        SqliteIndex::open(dir.path().join("search.sqlite3")).context("open benchmark search")?;

    let inbox = archive.mailbox("bench@moonmail.test", "INBOX")?;
    let folders = [
        inbox,
        archive.mailbox("bench@moonmail.test", "Archive")?,
        archive.mailbox("bench@moonmail.test", "Sent")?,
        archive.mailbox("bench@moonmail.test", "Work")?,
        archive.mailbox("bench@moonmail.test", "Receipts")?,
    ];

    let (plain_ids, html_ids, large_ids) =
        seed_corpus(&mut archive, &blobs, &parser, &folders, config.messages)?;

    // Build warm FTS5 index across all seeded messages.
    loop {
        let work = archive.index_work(512)?;
        let Some(last) = work.last() else {
            break;
        };
        let through = last.sequence;
        let changes: Vec<_> = work
            .iter()
            .map(|item| IndexChange::Upsert(item.id, &item.document))
            .collect();
        index.apply(&changes)?;
        archive.acknowledge_index(through)?;
    }
    let _ = archive.wal_checkpoint_truncate();
    let _ = index.wal_checkpoint_truncate();
    drop(archive);
    drop(index);

    // Open read-only handles matching the interactive UI read path.
    let mut reader = Archive::open_read_only_searchable(dir.path())?;
    let ro_index = SqliteIndex::open_read_only(dir.path().join("search.sqlite3"))?;

    let start_mb = sample_rss_mb().unwrap_or(0.0);
    let mut peak_mb = start_mb;
    let mut observe_rss = || {
        if let Some(mb) = sample_rss_mb()
            && mb > peak_mb
        {
            peak_mb = mb;
        }
    };

    // Warm prepared statements and OS page cache before timed measurements.
    for pool in [&plain_ids, &html_ids, &large_ids] {
        if let Some(&id) = pool.first() {
            let detail = reader.detail(id)?;
            let raw = blobs.get(&detail.blob)?;
            let _ = parser.parse(&raw)?;
            let _ = reader.correspondence(id, 50)?;
        }
    }
    let _ = reader.page(&MailQuery::default(), 75)?;

    // 1. Click-select workload across plain, html, and large-attachment messages.
    let mut click_all = Vec::with_capacity(config.clicks);
    let mut click_plain = Vec::new();
    let mut click_html = Vec::new();
    let mut click_large = Vec::new();
    for step in 0..config.clicks {
        let (kind, pool) = match step % 3 {
            0 => ("plain", &plain_ids),
            1 => ("html", &html_ids),
            _ => ("large", &large_ids),
        };
        let Some(&id) = pool.get((step / 3) % pool.len().max(1)) else {
            continue;
        };
        let started = Instant::now();
        let detail = reader.detail(id)?;
        let raw = blobs.get(&detail.blob)?;
        let _parsed = parser.parse(&raw)?;
        let _related = reader.correspondence(id, 50)?;
        let elapsed = started.elapsed();
        click_all.push(elapsed);
        match kind {
            "plain" => click_plain.push(elapsed),
            "html" => click_html.push(elapsed),
            _ => click_large.push(elapsed),
        }
        if step % 15 == 0 {
            observe_rss();
        }
    }
    observe_rss();

    // 2. Message list pagination workload across folders & sort orders.
    let mut page_samples = Vec::with_capacity(config.pages);
    for step in 0..config.pages {
        let query = MailQuery {
            mailbox: if step % 3 == 0 {
                None
            } else {
                Some(folders[step % folders.len()])
            },
            sort: match step % 3 {
                0 => SortField::Date,
                1 => SortField::Sender,
                _ => SortField::Subject,
            },
            ascending: step % 2 == 1,
            ..MailQuery::default()
        };
        let started = Instant::now();
        let _page = reader.page(&query, 75)?;
        page_samples.push(started.elapsed());
    }
    observe_rss();

    // 3. Interactive FTS5 search workload.
    let search_terms = [
        "body:quarterly",
        "body:invoice",
        "body:architecture",
        "body:checkpoint",
        "body:nonexistenttokenxyz",
    ];
    let mut search_samples = Vec::with_capacity(40);
    for step in 0..40usize {
        let term = search_terms[step % search_terms.len()];
        let pred = moonmail_search::parse_query(term)?;
        let query = MailQuery {
            search_matches: true,
            ..MailQuery::default()
        };
        let started = Instant::now();
        reader.prepare_predicate(&ro_index, &pred)?;
        let _page = reader.page(&query, 75)?;
        search_samples.push(started.elapsed());
    }
    observe_rss();

    // 4. Folder switch workload.
    let mut switch_samples = Vec::with_capacity(60);
    for step in 0..60usize {
        let target = folders[step % folders.len()];
        let query = MailQuery {
            mailbox: Some(target),
            ..MailQuery::default()
        };
        let started = Instant::now();
        let _boxes = reader.mailboxes()?;
        let _page = reader.page(&query, 75)?;
        switch_samples.push(started.elapsed());
    }
    observe_rss();

    let rest_mb = sample_rss_mb().unwrap_or(start_mb);
    if rest_mb > peak_mb {
        peak_mb = rest_mb;
    }

    let report = BenchReport {
        schema_version: REPORT_SCHEMA_VERSION,
        label: config.label.clone(),
        timestamp: chrono::Utc::now().to_rfc3339(),
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        messages: config.messages,
        memory_mb: MemorySnapshot {
            start_mb,
            peak_mb,
            rest_mb,
        },
        metrics: BenchMetrics {
            click_select_ms: LatencyStats::from_durations(&click_all),
            click_select_plain_ms: LatencyStats::from_durations(&click_plain),
            click_select_html_ms: LatencyStats::from_durations(&click_html),
            click_select_large_ms: LatencyStats::from_durations(&click_large),
            list_page_ms: LatencyStats::from_durations(&page_samples),
            search_ms: LatencyStats::from_durations(&search_samples),
            folder_switch_ms: LatencyStats::from_durations(&switch_samples),
        },
    };

    if let Some(out) = &config.out {
        if let Some(parent) = out.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(out, serde_json::to_vec_pretty(&report)?)?;
    }

    Ok(report)
}

fn seed_corpus(
    archive: &mut Archive,
    blobs: &FileBlobs,
    parser: &StalwartParser,
    folders: &[i64],
    count: usize,
) -> Result<(
    Vec<moonmail_core::MessageId>,
    Vec<moonmail_core::MessageId>,
    Vec<moonmail_core::MessageId>,
)> {
    let inbox = folders[0];
    let showcase = 30.min(count);
    let bulk = count.saturating_sub(showcase);

    // Pre-write 15 reusable template blobs so bulk seeding stays fast while
    // every message points to a real on-disk FileBlobs payload.
    let mut templates = Vec::with_capacity(15);
    for t in 0..15usize {
        let raw = bulk_message(t);
        blobs.put(raw.as_bytes())?;
        templates.push(raw);
    }

    for seq in 0..bulk {
        let mailbox = if seq % 10 < 6 {
            inbox
        } else {
            folders[seq % folders.len()]
        };
        let raw = &templates[seq % templates.len()];
        let stored = StoredMime::prepare(parser, blobs, raw.as_bytes())?;
        let origin = format!("bench-bulk-{seq}");
        archive.ingest_stored_with_keywords(
            IncomingMessage {
                account: "bench@moonmail.test",
                mailbox,
                origin: &origin,
                epoch: 1,
                uid: None,
                seen: seq % 4 != 0,
                starred: seq % 19 == 0,
                received_at: 1_700_000_000 + seq as i64,
                raw: stored,
            },
            &[],
        )?;
    }

    let mut plain_ids = Vec::new();
    let mut html_ids = Vec::new();
    let mut large_ids = Vec::new();

    for i in 0..showcase {
        let seq = bulk + i;
        let (kind, raw) = match i % 3 {
            0 => ("plain", plain_showcase(seq)),
            1 => ("html", html_showcase(seq)),
            _ => ("large", large_attachment_showcase(seq)),
        };
        let stored = StoredMime::prepare(parser, blobs, raw.as_bytes())?;
        let origin = format!("bench-show-{seq}");
        let id = archive.ingest_stored_with_keywords(
            IncomingMessage {
                account: "bench@moonmail.test",
                mailbox: inbox,
                origin: &origin,
                epoch: 1,
                uid: None,
                seen: true,
                starred: false,
                received_at: 1_700_000_000 + seq as i64,
                raw: stored,
            },
            &[],
        )?;
        match kind {
            "plain" => plain_ids.push(id),
            "html" => html_ids.push(id),
            _ => large_ids.push(id),
        }
    }

    Ok((plain_ids, html_ids, large_ids))
}

fn bulk_message(template: usize) -> String {
    let topic = match template % 5 {
        0 => "quarterly checkpoint roadmap",
        1 => "invoice reconciliation summary",
        2 => "architecture review notes",
        3 => "release readiness status",
        _ => "incident follow-up report",
    };
    format!(
        "From: Colleague {template} <colleague{template}@bench.test>\r\n\
         To: Bench <bench@moonmail.test>\r\n\
         Subject: {topic} #{template}\r\n\
         Message-ID: <bulk-{template}@bench.test>\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n\
         Synthetic benchmark message covering {topic} with checkpoint details and steady prose.\r\n"
    )
}

fn plain_showcase(seq: usize) -> String {
    let sender = seq % 8;
    format!(
        "From: Plain Sender {sender} <plain{sender}@bench.test>\r\n\
         To: Bench <bench@moonmail.test>\r\n\
         Subject: Plain quarterly status #{seq}\r\n\
         Message-ID: <plain-{seq}@bench.test>\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n\
         Hello,\r\n\r\n\
         Quarterly checkpoint summary for batch {seq}.\r\n\
         - Latency target: under 100 ms\r\n\
         - Memory growth: flat line under 5%/hr\r\n\r\n\
         Regards,\r\nPlain Sender {sender}\r\n"
    )
}

fn html_showcase(seq: usize) -> String {
    let sender = seq % 8;
    format!(
        "From: HTML Sender {sender} <html{sender}@bench.test>\r\n\
         To: Bench <bench@moonmail.test>\r\n\
         Subject: HTML invoice summary #{seq}\r\n\
         Message-ID: <html-{seq}@bench.test>\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/alternative; boundary=alt-{seq}\r\n\r\n\
         --alt-{seq}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n\
         Invoice reconciliation #{seq}.\r\n\
         --alt-{seq}\r\n\
         Content-Type: text/html; charset=utf-8\r\n\r\n\
         <html><body><h1>Invoice #{seq}</h1><table><tr><th>Item</th><th>Qty</th></tr>\
         <tr><td>Diagnostics</td><td>1</td></tr><tr><td>Architecture review</td><td>2</td></tr>\
         </table></body></html>\r\n\
         --alt-{seq}--\r\n"
    )
}

fn large_attachment_showcase(seq: usize) -> String {
    let payload = "B".repeat(262_144); // 256 KiB attachment payload per large message
    format!(
        "From: Reports <reports@bench.test>\r\n\
         To: Bench <bench@moonmail.test>\r\n\
         Subject: Large attachment report #{seq}\r\n\
         Message-ID: <large-{seq}@bench.test>\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=mix-{seq}\r\n\r\n\
         --mix-{seq}\r\n\
         Content-Type: text/html; charset=utf-8\r\n\r\n\
         <html><body><p>Attached synthetic bundle #{seq} for quarterly checkpoint.</p></body></html>\r\n\
         --mix-{seq}\r\n\
         Content-Type: application/octet-stream; name=\"report-{seq}.bin\"\r\n\
         Content-Disposition: attachment; filename=\"report-{seq}.bin\"\r\n\r\n\
         {payload}\r\n\
         --mix-{seq}--\r\n"
    )
}
