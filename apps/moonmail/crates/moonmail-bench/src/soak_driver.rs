//! Continuous local soak workload driving real IMAP TLS sync, SMTP TLS
//! deliveries, message reads, FTS5 searches, folder switches, and rest plateaus
//! against `moonmail-test-maild`.

use {
    anyhow::{Context, Result},
    moonmail_bench::metrics::sample_rss_mb,
    moonmail_core::{BlobStore, IndexChange, MailQuery, MailRepository, MimeParser, SearchIndex},
    moonmail_mime::StalwartParser,
    moonmail_network::{
        Account, LoginSecret, Provider, RustImap, SmtpSubmission, TlsMode, synchronize_cancellable,
    },
    moonmail_search::SqliteIndex,
    moonmail_store::{Archive, FileBlobs},
    moonmail_test_maild::{ACCOUNTS, Endpoints, PASSWORD},
    serde_json::json,
    std::{
        io::{self, Write as _},
        path::{Path, PathBuf},
        sync::Arc,
        thread,
        time::{Duration, Instant},
    },
};

#[derive(Clone, Debug)]
pub struct SoakConfig {
    pub maild_state: PathBuf,
    pub data_dir: PathBuf,
    pub duration: Duration,
    pub cycle: Duration,
    pub deliver_per_cycle: usize,
    pub reads_per_cycle: usize,
    /// Deliberate leak size (KiB) retained per opened message for break-check
    /// verification; 0 in normal soak runs.
    pub leak_kb_per_read: usize,
}

struct MaildTls {
    endpoints: Endpoints,
    imap: native_tls::TlsConnector,
    smtp: tokio_rustls::TlsConnector,
}

impl MaildTls {
    fn load(state_dir: &Path) -> Result<Self> {
        let endpoints: Endpoints = serde_json::from_slice(
            &std::fs::read(state_dir.join("ready.json")).context("read ready.json")?,
        )
        .context("parse ready.json")?;
        let ca = std::fs::read(state_dir.join("ca.der")).context("read ca.der")?;
        let imap = native_tls::TlsConnector::builder()
            .disable_built_in_roots(true)
            .add_root_certificate(native_tls::Certificate::from_der(&ca)?)
            .build()?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(rustls::pki_types::CertificateDer::from(ca))?;
        let client_cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
        Ok(Self {
            endpoints,
            imap,
            smtp: Arc::new(client_cfg).into(),
        })
    }

    fn account(&self, address: &str) -> Result<Account> {
        let mut account = Account::preset(Provider::Other, address)?;
        account.imap_host = "localhost".into();
        account.smtp_host = "localhost".into();
        account.imap_tls = TlsMode::Implicit;
        account.smtp_tls = TlsMode::Implicit;
        account.imap_port = self.endpoints.imap_tls;
        account.smtp_port = self.endpoints.smtp_tls;
        Ok(account)
    }
}

fn test_secret() -> LoginSecret {
    LoginSecret {
        bearer: false,
        value: PASSWORD.into(),
    }
}

fn emit_event(event: serde_json::Value) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{event}");
    let _ = out.flush();
}

pub fn execute(config: &SoakConfig) -> Result<()> {
    std::fs::create_dir_all(&config.data_dir)?;
    let tls = MaildTls::load(&config.maild_state)?;
    let alice = tls.account(ACCOUNTS[0])?;
    let bob = tls.account(ACCOUNTS[1])?;
    let secret = test_secret();
    let bob_write = bob.write_access()?;

    let mut archive = Archive::open(&config.data_dir)?;
    let blobs = FileBlobs::new(&config.data_dir);
    let mut index = SqliteIndex::open(config.data_dir.join("search.sqlite3"))?;
    let parser = StalwartParser::default();

    let started = Instant::now();
    emit_event(json!({
        "event": "phase",
        "cycle": 0,
        "phase": "initial_sync",
        "elapsed_s": 0.0,
        "rss_mb": sample_rss_mb(),
    }));

    // Initial full sync of the seeded corpus from moonmail-test-maild over IMAP TLS.
    let mut incoming = RustImap::connect_with_tls(&alice, &secret, &tls.imap)?;
    synchronize_cancellable(
        &mut incoming,
        &alice,
        &mut archive,
        &blobs,
        |_| {},
        || false,
    )?;
    drop(incoming);
    drain_index(&archive, &blobs, &mut index)?;

    let mut total_delivered: u64 = 0;
    let mut total_reads: u64 = 0;
    let mut total_searches: u64 = 0;
    let mut total_switches: u64 = 0;
    let mut read_cursor: usize = 0;
    let mut cycle: u64 = 0;
    // Intentionally populated only when `--leak-kb-per-read > 0` (break-check).
    let mut leak_sink: Vec<Vec<u8>> = Vec::new();

    emit_event(json!({
        "event": "ready",
        "elapsed_s": round3(started.elapsed().as_secs_f64()),
        "rss_mb": sample_rss_mb(),
        "total_messages": archive.total()?,
    }));

    let search_terms = [
        "body:quarterly",
        "body:report",
        "body:soak",
        "body:status",
        "subject:deliver",
    ];

    while started.elapsed() < config.duration {
        cycle += 1;
        let cycle_start = Instant::now();

        // 1. Continuous delivery over SMTP TLS + incremental IMAP TLS sync + FTS5 index.
        emit_event(json!({
            "event": "phase",
            "cycle": cycle,
            "phase": "deliver_sync",
            "elapsed_s": round3(started.elapsed().as_secs_f64()),
            "rss_mb": sample_rss_mb(),
        }));
        let smtp = SmtpSubmission {
            account: bob.clone(),
            secret: secret.clone(),
        };
        for d in 0..config.deliver_per_cycle {
            total_delivered += 1;
            let raw = format!(
                "From: Bob <{}>\r\n\
                 To: Alice <{}>\r\n\
                 Subject: Soak delivery #{total_delivered} (cycle {cycle}.{d})\r\n\
                 Message-ID: <soak-{cycle}-{d}-{total_delivered}@moonmail.test>\r\n\
                 Content-Type: text/plain; charset=utf-8\r\n\r\n\
                 Continuous soak test delivery {total_delivered} covering quarterly status report.\r\n",
                bob.email, alice.email
            );
            smtp.submit_with_tls(
                &bob_write,
                tls.smtp.clone(),
                &bob.email,
                std::slice::from_ref(&alice.email),
                raw.as_bytes(),
            )?;
        }
        let mut incoming = RustImap::connect_with_tls(&alice, &secret, &tls.imap)?;
        synchronize_cancellable(
            &mut incoming,
            &alice,
            &mut archive,
            &blobs,
            |_| {},
            || false,
        )?;
        drop(incoming);
        drain_index(&archive, &blobs, &mut index)?;

        // 2. Continuous reads (detail + blob + MIME parse + correspondence).
        emit_event(json!({
            "event": "phase",
            "cycle": cycle,
            "phase": "read",
            "elapsed_s": round3(started.elapsed().as_secs_f64()),
            "rss_mb": sample_rss_mb(),
        }));
        let page = archive.page(&MailQuery::default(), 200)?;
        if !page.rows.is_empty() {
            for _ in 0..config.reads_per_cycle {
                let row = &page.rows[read_cursor % page.rows.len()];
                read_cursor = read_cursor.wrapping_add(1);
                let detail = archive.detail(row.id)?;
                let raw = blobs.get(&detail.blob)?;
                let _parsed = parser.parse(&raw)?;
                let _related = archive.correspondence(row.id, 50)?;
                total_reads += 1;
                if config.leak_kb_per_read > 0 {
                    // Touch every page so OS resident memory actually grows.
                    let mut block = vec![0u8; config.leak_kb_per_read * 1024];
                    for chunk in block.chunks_mut(4096) {
                        if let Some(first) = chunk.first_mut() {
                            *first = (total_reads & 0xFF) as u8;
                        }
                    }
                    leak_sink.push(block);
                }
            }
        }

        // 3. FTS5 searches + opening top results.
        emit_event(json!({
            "event": "phase",
            "cycle": cycle,
            "phase": "search",
            "elapsed_s": round3(started.elapsed().as_secs_f64()),
            "rss_mb": sample_rss_mb(),
        }));
        for term in search_terms {
            let pred = moonmail_search::parse_query(term)?;
            archive.prepare_predicate(&index, &pred)?;
            let hits = archive.page(
                &MailQuery {
                    search_matches: true,
                    ..MailQuery::default()
                },
                50,
            )?;
            if let Some(first) = hits.rows.first() {
                let _ = archive.detail(first.id)?;
            }
            total_searches += 1;
        }

        // 4. Folder switches across every mailbox.
        emit_event(json!({
            "event": "phase",
            "cycle": cycle,
            "phase": "folder_switch",
            "elapsed_s": round3(started.elapsed().as_secs_f64()),
            "rss_mb": sample_rss_mb(),
        }));
        let mailboxes = archive.mailboxes()?;
        for mailbox in &mailboxes {
            let _ = archive.page(
                &MailQuery {
                    mailbox: Some(mailbox.id),
                    ..MailQuery::default()
                },
                75,
            )?;
            total_switches += 1;
        }

        // 5. Rest plateau: let transient allocations drop and settle.
        let rest_budget = config
            .cycle
            .saturating_sub(cycle_start.elapsed())
            .max(Duration::from_secs(2))
            .min(
                config
                    .duration
                    .saturating_sub(started.elapsed())
                    .max(Duration::from_secs(1)),
            );
        emit_event(json!({
            "event": "phase",
            "cycle": cycle,
            "phase": "rest",
            "elapsed_s": round3(started.elapsed().as_secs_f64()),
            "rss_mb": sample_rss_mb(),
            "rest_secs": round3(rest_budget.as_secs_f64()),
        }));
        let rest_end = Instant::now() + rest_budget;
        while Instant::now() < rest_end && started.elapsed() < config.duration {
            let step = rest_end
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(500));
            thread::sleep(step);
        }
        emit_event(json!({
            "event": "phase_end",
            "cycle": cycle,
            "phase": "rest",
            "elapsed_s": round3(started.elapsed().as_secs_f64()),
            "rss_mb": sample_rss_mb(),
            "total_messages": archive.total()?,
            "delivered": total_delivered,
            "reads": total_reads,
            "searches": total_searches,
            "switches": total_switches,
            "leaked_blocks": leak_sink.len(),
        }));
    }

    emit_event(json!({
        "event": "done",
        "cycles": cycle,
        "elapsed_s": round3(started.elapsed().as_secs_f64()),
        "rss_mb": sample_rss_mb(),
        "total_messages": archive.total()?,
        "delivered": total_delivered,
        "reads": total_reads,
        "searches": total_searches,
        "switches": total_switches,
        "leaked_blocks": leak_sink.len(),
    }));

    Ok(())
}

fn drain_index(archive: &Archive, blobs: &FileBlobs, index: &mut SqliteIndex) -> Result<()> {
    loop {
        let mut work = archive.index_work(256)?;
        let Some(last) = work.last() else {
            break;
        };
        let through = last.sequence;
        for entry in &mut work {
            if let Ok(raw) = blobs.get(&entry.blob)
                && let Ok(names) = moonmail_mime::attachment_filenames(&raw)
            {
                entry.document.filenames = names.join("\n");
            }
        }
        let changes: Vec<_> = work
            .iter()
            .map(|item| IndexChange::Upsert(item.id, &item.document))
            .collect();
        index.apply(&changes)?;
        archive.acknowledge_index(through)?;
    }
    Ok(())
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}
