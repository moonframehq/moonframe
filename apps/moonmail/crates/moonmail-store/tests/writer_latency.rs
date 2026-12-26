//! Run in a separate integration test binary so the other archive tests
//! cannot add filesystem contention to the four writers under measurement.

use {
    moonmail_core::MailRepository,
    moonmail_mime::StalwartParser,
    moonmail_store::{Archive, ArchiveWriter, FileBlobs, IncomingMessage, StoredMime},
    std::{
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicU64, Ordering},
        },
        time::{Duration, Instant},
    },
};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

/// How many low writes may go before nine in ten interactive ones: the one the
/// writer is at, and one more that starts as the interactive one is on its way.
/// In turn with the four low writers it would be all of theirs. This is what
/// the high lane promises, on any disk.
const LOW_BEFORE_HIGH_P90: u64 = 2;
/// The slowest an interactive write may be, at p99, except on Windows and in
/// CI: a few wait for the writer's 3 MiB WAL checkpoint, which is as slow as
/// the disk, and CI's are shared. It took from 50 to 690 ms on GitHub's Windows
/// runners, and over 28 ms where four VMs have one disk. The median, under 1 ms
/// there, is held everywhere.
const WRITE_P99: Duration = Duration::from_millis(25);
const WRITE_P50: Duration = Duration::from_millis(25);

#[test]
fn four_low_writers_never_starve_high_priority_writes_or_produce_sqlite_busy() -> Result {
    // With 100 writes, p99 is the second slowest request. Pool ten independent
    // runs so a short stall on a shared runner doesn't dominate the tail.
    // Reset each archive to keep the same workload and low-priority backlog.
    let (mut latencies, mut low_before) = (Vec::new(), Vec::new());
    for _ in 0..10 {
        measure_writes(&mut latencies, &mut low_before)?;
    }

    low_before.sort_unstable();
    let before = low_before[(low_before.len() * 9).div_ceil(10) - 1];
    eprintln!("low writes before a write_high, p90: {before}");
    assert!(
        before <= LOW_BEFORE_HIGH_P90,
        "{before} low writes went before a write_high at p90, over {LOW_BEFORE_HIGH_P90}"
    );

    latencies.sort_unstable();
    let rank = (latencies.len() * 99).div_ceil(100);
    let p99 = latencies[rank - 1];
    let p50 = latencies[latencies.len() / 2];
    eprintln!("write_high p99 over {} writes: {p99:?}", latencies.len());
    assert!(
        p50 < WRITE_P50,
        "write_high p50 {p50:?} reached the {WRITE_P50:?} limit under 4 low writers"
    );
    assert!(
        cfg!(windows) || std::env::var_os("CI").is_some() || p99 < WRITE_P99,
        "write_high p99 {p99:?} reached the {WRITE_P99:?} limit under 4 low writers (tail: {:?})",
        &latencies[rank - 1..]
    );
    Ok(())
}

fn measure_writes(latencies: &mut Vec<Duration>, low_before: &mut Vec<u64>) -> Result {
    let dir = tempfile::tempdir()?;
    let writer = ArchiveWriter::start(dir.path())?;
    let handle = writer.handle();
    let inbox = handle.write_high(|archive| archive.mailbox("me@example.org", "INBOX"))?;

    // Seed one interactive target message.
    let parser = StalwartParser::default();
    let blobs = FileBlobs::new(dir.path());
    let stored = StoredMime::prepare(
        &parser,
        &blobs,
        b"From: Alice <alice@example.org>\r\nTo: me@example.org\r\nSubject: Interactive\r\n\r\nTarget",
    )?;
    let target = handle.write_high(move |archive| {
        archive.ingest_stored_with_keywords(
            IncomingMessage {
                account: "me@example.org",
                mailbox: inbox,
                origin: "interactive-target",
                epoch: 1,
                uid: None,
                seen: false,
                starred: false,
                received_at: 1_700_000_000,
                raw: stored,
            },
            &[],
        )
    })?;

    // Pre-prepare payloads off-writer so the 4 low threads truly saturate the
    // ArchiveWriter low queue with back-to-back SQLite commits rather than
    // spending their time in macOS APFS fsync barriers for blob creation.
    let mut prepared_batches: Vec<Vec<(String, StoredMime)>> = (0..4)
        .map(|worker_id| {
            (0..200u64)
                .map(|seq| {
                    let raw = format!(
                        "From: Sync <sync-{worker_id}@example.org>\r\nTo: me@example.org\r\nSubject: Batch {worker_id}-{seq}\r\n\r\nSynthetic payload"
                    );
                    // Reuse a single pre-stored blob content via an in-memory BlobStore
                    // so StoredMime::prepare runs full MIME parsing without 4x APFS fsyncs.
                    struct MemBlobs;
                    impl moonmail_core::BlobStore for MemBlobs {
                        type Error = moonmail_store::BlobError;
                        fn put(&self, bytes: &[u8]) -> std::result::Result<String, Self::Error> {
                            Ok(moonmail_store::content_digest(bytes))
                        }
                        fn get(&self, _: &str) -> std::result::Result<Vec<u8>, Self::Error> {
                            Err(moonmail_store::BlobError::ExternalMissing)
                        }
                    }
                    let stored = StoredMime::prepare(&parser, &MemBlobs, raw.as_bytes())?;
                    Ok((format!("low-{worker_id}-{seq}"), stored))
                })
                .collect::<Result<Vec<_>>>()
        })
        .collect::<Result<Vec<_>>>()?;

    let stop = Arc::new(AtomicBool::new(false));
    let low_commits = Arc::new(AtomicU64::new(0));
    let mut low_workers = Vec::new();
    for (worker_id, items) in prepared_batches.drain(..).enumerate() {
        let handle = handle.clone();
        let stop = stop.clone();
        let low_commits = low_commits.clone();
        low_workers.push(std::thread::spawn(
            move || -> std::result::Result<(), String> {
                for (seq, (origin, stored)) in items.into_iter().enumerate() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    handle
                        .write_low(move |archive| {
                            archive.ingest_stored_with_keywords(
                                IncomingMessage {
                                    account: "me@example.org",
                                    mailbox: inbox,
                                    origin: &origin,
                                    epoch: 1,
                                    uid: None,
                                    seen: false,
                                    starred: false,
                                    received_at: 1_700_000_000 + (worker_id * 1000 + seq) as i64,
                                    raw: stored,
                                },
                                &[],
                            )
                        })
                        .map_err(|e| e.to_string())?;
                    low_commits.fetch_add(1, Ordering::Relaxed);
                }
                Ok(())
            },
        ));
    }

    // Let low writers saturate the queue briefly.
    let warmup = Instant::now();
    while low_commits.load(Ordering::Relaxed) < 8 {
        if low_workers.iter().any(std::thread::JoinHandle::is_finished) {
            break;
        }
        assert!(
            warmup.elapsed() < Duration::from_secs(10),
            "low writers stalled during warmup"
        );
        std::thread::sleep(Duration::from_millis(2));
    }

    let reader = Archive::open_read_only(dir.path())?;
    let before = low_commits.load(Ordering::Relaxed);
    for i in 0..100usize {
        let flagged = i % 2 == 0;
        let writes = handle.clone();
        let start = Instant::now();
        let asked = handle.generation();
        let begun = handle.write_high(move |archive| {
            let begun = writes.generation();
            archive.set_flag(target, "flagged", flagged)?;
            Ok(begun)
        })?;
        latencies.push(start.elapsed());
        low_before.push(begun - asked);
        // Read-your-own-writes immediately visible on a read-only handle.
        assert_eq!(reader.detail(target)?.summary.starred, flagged);
        std::thread::sleep(Duration::from_millis(2));
    }

    let after = low_commits.load(Ordering::Relaxed);
    stop.store(true, Ordering::Release);
    for worker in low_workers {
        worker
            .join()
            .map_err(|_| "low writer thread panicked")?
            .map_err(|e| format!("low writer failed: {e}"))?;
    }

    assert!(after > before, "no low writes completed during measurement");
    writer.shutdown();
    Ok(())
}
