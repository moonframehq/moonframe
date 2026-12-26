//! Dedicated background thread draining `ai_hook_queue`.
//!
//! Woken by [`ArchiveWriterHandle::subscribe`] whenever a write commits (zero
//! idle polling). Stops promptly on drop without blocking application exit.
// The app starts the worker only outside tests, and its own tests are Unix
// only, so a Windows test build uses none of it.
#![cfg_attr(all(test, not(unix)), allow(dead_code))]
use {
    super::{execute_job, resolve_runner},
    moonmail_search::SqliteIndex,
    moonmail_store::{Archive, ArchiveWriterHandle, HookRunState, SpamSieveScope},
    std::{
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    },
};

const CIRCUIT_BREAKER_LIMIT: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wake {
    // keep-sorted start
    Commit,
    Retry,
    // keep-sorted end
}

#[derive(Clone, Debug)]
pub enum HookWorkerEvent {
    // keep-sorted start
    CircuitBroken(String),
    Finished {
        hook_name: String,
        state: HookRunState,
        wrote_mail: bool,
        circuit_open: bool,
    },
    // keep-sorted end
}

pub struct Worker {
    wake: mpsc::Sender<Wake>,
    stop: Arc<AtomicBool>,
    writer: ArchiveWriterHandle,
    subscription: u64,
    pub events: mpsc::Receiver<HookWorkerEvent>,
}

impl Worker {
    pub fn start(root: PathBuf, writer: ArchiveWriterHandle) -> std::io::Result<Self> {
        let (wake, inbox) = mpsc::channel();
        let (outbox, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let wake_sub = wake.clone();
        let subscription = writer.subscribe(move |_| {
            let _ = wake_sub.send(Wake::Commit);
        });
        let writer_thread = writer.clone();
        let moonmail_bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("moonmail"));
        std::thread::Builder::new()
            .name("moonmail-hooks".into())
            .spawn(move || {
                run_loop(
                    &root,
                    &writer_thread,
                    &moonmail_bin,
                    &inbox,
                    &outbox,
                    &stop_thread,
                );
            })?;
        // Kick once on startup to drain any jobs queued before restart.
        let _ = wake.send(Wake::Commit);
        Ok(Self {
            wake,
            stop,
            writer,
            subscription,
            events,
        })
    }

    /// Wake the worker after a manual test enqueue (does not clear an open circuit).
    pub fn wake(&self) {
        let _ = self.wake.send(Wake::Commit);
    }

    /// Explicitly reset an open circuit breaker and resume automatic draining.
    pub fn retry(&self) {
        let _ = self.wake.send(Wake::Retry);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.writer.unsubscribe(self.subscription);
        let _ = self.wake.send(Wake::Commit);
    }
}

fn run_loop(
    root: &Path,
    writer: &ArchiveWriterHandle,
    moonmail_bin: &Path,
    inbox: &mpsc::Receiver<Wake>,
    outbox: &mpsc::Sender<HookWorkerEvent>,
    stop: &AtomicBool,
) {
    let mut consecutive_failures: u32 = 0;
    let mut circuit_open = false;
    let mut waiting_for_index = false;

    while !stop.load(Ordering::Acquire) {
        let first = if waiting_for_index {
            match inbox.recv_timeout(Duration::from_secs(2)) {
                Ok(msg) => Some(msg),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match inbox.recv() {
                Ok(msg) => Some(msg),
                Err(_) => return,
            }
        };
        // Coalesce bursts of commits; only an explicit `Wake::Retry` resets an open circuit.
        let mut got_retry = first == Some(Wake::Retry);
        for msg in inbox.try_iter() {
            if msg == Wake::Retry {
                got_retry = true;
            }
        }
        if got_retry {
            circuit_open = false;
            consecutive_failures = 0;
        }
        waiting_for_index = false;

        while !stop.load(Ordering::Acquire) {
            let Ok(reader) = Archive::open_read_only(root) else {
                break;
            };
            let Ok(Some(job)) = reader.next_ai_hook_job() else {
                break;
            };
            if circuit_open && !job.manual {
                break;
            }

            // If scoped to a smart mailbox, verify membership post-index.
            if !job.manual
                && let Some(smart_id) = job.hook.smart_mailbox
            {
                match check_smart_scope(root, &reader, smart_id, job.message_id) {
                    Ok(Some(true)) => {},
                    Ok(Some(false)) => {
                        let job_clone = job.clone();
                        let _ = writer.write_low_labeled("hook_skip_scope", move |a| {
                            a.record_hook_skip(
                                &job_clone,
                                HookRunState::Skipped,
                                "Outside smart mailbox",
                            )
                        });
                        continue;
                    },
                    Ok(None) => {
                        // Search index has not indexed this message yet; recheck shortly
                        // without stalling until an unrelated archive commit.
                        waiting_for_index = true;
                        break;
                    },
                    Err(error) => {
                        tracing::warn!(%error, "ai hook smart scope check failed");
                        let job_clone = job.clone();
                        let reason = format!("{error:#}");
                        let _ = writer.write_low_labeled("hook_skip_err", move |a| {
                            a.record_hook_skip(&job_clone, HookRunState::Skipped, &reason)
                        });
                        continue;
                    },
                }
            }

            let runner = match resolve_runner(&job.hook.runner) {
                Ok(runner) => runner,
                Err(error) => {
                    let msg = error.to_string();
                    let job_clone = job.clone();
                    let msg_clone = msg.clone();
                    let _ = writer.write_low_labeled("hook_unavailable", move |a| {
                        a.record_hook_skip(&job_clone, HookRunState::Failed, &msg_clone)
                    });
                    if !job.manual {
                        consecutive_failures += 1;
                    }
                    let tripped = !job.manual && consecutive_failures >= CIRCUIT_BREAKER_LIMIT;
                    if tripped {
                        circuit_open = true;
                    }
                    let _ = outbox.send(HookWorkerEvent::Finished {
                        hook_name: job.hook.name.clone(),
                        state: HookRunState::Failed,
                        wrote_mail: false,
                        circuit_open,
                    });
                    if tripped {
                        let _ = outbox.send(HookWorkerEvent::CircuitBroken(msg));
                        break;
                    }
                    continue;
                },
            };

            let wrote_profile = job.hook.profile != moonmail_store::HookProfile::ReadOnly;
            match execute_job(root, writer, &job, &runner, moonmail_bin) {
                Ok(state) => {
                    if !job.manual {
                        if matches!(
                            state,
                            HookRunState::Done | HookRunState::Skipped | HookRunState::RateLimited
                        ) {
                            consecutive_failures = 0;
                        } else {
                            consecutive_failures += 1;
                        }
                    }
                    let tripped = !job.manual && consecutive_failures >= CIRCUIT_BREAKER_LIMIT;
                    if tripped {
                        circuit_open = true;
                    }
                    let _ = outbox.send(HookWorkerEvent::Finished {
                        hook_name: job.hook.name.clone(),
                        state,
                        wrote_mail: wrote_profile && state == HookRunState::Done,
                        circuit_open,
                    });
                    if tripped {
                        let _ = outbox.send(HookWorkerEvent::CircuitBroken(format!(
                            "AI hooks paused after {CIRCUIT_BREAKER_LIMIT} consecutive failures ({state})"
                        )));
                        break;
                    }
                },
                Err(error) => {
                    let msg = format!("{error:#}");
                    tracing::warn!(hook = %job.hook.name, %msg, "ai hook execution failed");
                    if !job.manual {
                        consecutive_failures += 1;
                        if consecutive_failures >= CIRCUIT_BREAKER_LIMIT {
                            circuit_open = true;
                            let _ = outbox.send(HookWorkerEvent::CircuitBroken(msg));
                            break;
                        }
                    }
                },
            }
        }
    }
}

/// Returns `Ok(Some(true))` if `message_id` matches `smart_id`, `Ok(Some(false))`
/// if not, or `Ok(None)` if the FTS index has not yet caught up.
fn check_smart_scope(
    root: &Path,
    archive: &Archive,
    smart_id: i64,
    message_id: moonmail_core::MessageId,
) -> anyhow::Result<Option<bool>> {
    let mut scope = SpamSieveScope::load(archive, smart_id, message_id)?;
    if !scope.terms().is_empty() {
        let index = SqliteIndex::open_read_only(root.join("search.sqlite3"))?;
        let Some(hits) = index.document_terms(message_id, scope.terms())? else {
            return Ok(None);
        };
        scope.set_matches(hits);
    }
    Ok(Some(scope.includes(archive)?))
}

#[cfg(all(test, unix))]
mod tests {
    use {
        super::*,
        moonmail_core::{MailRepository, MailboxRole},
        moonmail_mime::StalwartParser,
        moonmail_store::{
            AiHook, ArchiveWriter, FileBlobs, HookMailScope, HookProfile, IncomingMessage,
        },
        std::time::{SystemTime, UNIX_EPOCH},
    };

    #[cfg(unix)]
    #[test]
    fn background_worker_runs_command_hook_on_archive_commit() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        moonmail_store::seed_demo(&mut archive, &FileBlobs::new(dir.path()))?;
        let target = archive.page(&moonmail_core::MailQuery::default(), 1)?.rows[0].id;
        let hook_id = archive.save_ai_hook(&AiHook {
            id: 0,
            revision: 0,
            name: "Echo command".into(),
            enabled: false,
            armed_at: 0,
            mailbox: None,
            smart_mailbox: None,
            source: String::new(),
            predicate: None,
            runner: "command".into(),
            model: String::new(),
            command: r#"printf '{"result":"Handled by shell command"}\n'"#.into(),
            prompt: "Process event".into(),
            profile: HookProfile::ReadOnly,
            mail_scope: HookMailScope::Message,
            unread_only: true,
            timeout_secs: 15,
            max_per_hour: 10,
        })?;
        drop(archive);

        let writer = ArchiveWriter::start(dir.path())?;
        let handle = writer.handle();
        let worker = Worker::start(dir.path().to_owned(), handle.clone())?;
        handle.write_high(move |a| a.enqueue_manual_hook(hook_id, target))?;

        let event = worker
            .events
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| anyhow::anyhow!("worker did not finish in time"))?;
        match event {
            HookWorkerEvent::Finished {
                hook_name,
                state,
                wrote_mail,
                circuit_open,
            } => {
                assert_eq!(hook_name, "Echo command");
                assert_eq!(state, HookRunState::Done);
                assert!(!wrote_mail);
                assert!(!circuit_open);
            },
            HookWorkerEvent::CircuitBroken(err) => anyhow::bail!("unexpected circuit break: {err}"),
        }
        drop(worker);

        let runs = Archive::open_read_only(dir.path())?.message_hook_runs(target, 5)?;
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].state, HookRunState::Done);
        assert_eq!(runs[0].summary, "Handled by shell command");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn circuit_breaker_stays_open_across_commits_until_explicit_retry() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let blobs = FileBlobs::new(dir.path());
        let inbox = archive.mailbox("me@example.org", "INBOX")?;
        archive.mailbox_server_role(inbox, Some(MailboxRole::Inbox))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(1_700_000_000);
        archive.save_ai_hook(&AiHook {
            id: 0,
            revision: 0,
            name: "Failing hook".into(),
            enabled: true,
            armed_at: now,
            mailbox: Some(inbox),
            smart_mailbox: None,
            source: String::new(),
            predicate: None,
            runner: "command".into(),
            model: String::new(),
            command: "exit 1".into(),
            prompt: "Fail".into(),
            profile: HookProfile::ReadOnly,
            mail_scope: HookMailScope::Message,
            unread_only: true,
            timeout_secs: 10,
            max_per_hour: 50,
        })?;
        // Queue 4 automatic arrivals: 3 should fail and trip the breaker, leaving #4 queued.
        for uid in 1..=4u32 {
            let raw = format!(
                "From: a@example.org\r\nTo: me@example.org\r\nSubject: Msg {uid}\r\n\r\nHi"
            );
            archive.ingest(
                &StalwartParser::default(),
                &blobs,
                IncomingMessage {
                    account: "me@example.org",
                    mailbox: inbox,
                    origin: &format!("cb-{uid}"),
                    epoch: 1,
                    uid: Some(uid),
                    seen: false,
                    starred: false,
                    received_at: now,
                    raw: raw.as_bytes(),
                },
            )?;
        }
        drop(archive);

        let writer = ArchiveWriter::start(dir.path())?;
        let handle = writer.handle();
        let worker = Worker::start(dir.path().to_owned(), handle.clone())?;

        let mut broke = false;
        for _ in 0..5 {
            match worker.events.recv_timeout(Duration::from_secs(5)) {
                Ok(HookWorkerEvent::CircuitBroken(_)) => {
                    broke = true;
                    break;
                },
                Ok(HookWorkerEvent::Finished { .. }) => {},
                Err(_) => break,
            }
        }
        assert!(broke, "circuit breaker should trip after 3 failures");

        // Trigger another ordinary commit wake: job #4 must NOT run while circuit is open.
        worker.wake();
        assert!(
            worker
                .events
                .recv_timeout(Duration::from_millis(300))
                .is_err(),
            "ordinary commit wake must not reopen the circuit"
        );
        assert!(
            Archive::open_read_only(dir.path())?
                .next_ai_hook_job()?
                .is_some()
        );

        // A successful manual test while the circuit is open reports `circuit_open: true`
        // and does not reopen automatic draining.
        let manual_hook_id = handle.write_high(move |a| {
            a.save_ai_hook(&AiHook {
                id: 0,
                revision: 0,
                name: "Manual echo".into(),
                enabled: false,
                armed_at: 0,
                mailbox: None,
                smart_mailbox: None,
                source: String::new(),
                predicate: None,
                runner: "command".into(),
                model: String::new(),
                command: r#"printf '{"result":"manual ok"}\n'"#.into(),
                prompt: "Manual".into(),
                profile: HookProfile::ReadOnly,
                mail_scope: HookMailScope::Message,
                unread_only: true,
                timeout_secs: 10,
                max_per_hour: 50,
            })
        })?;
        let target = Archive::open_read_only(dir.path())?
            .page(&moonmail_core::MailQuery::default(), 1)?
            .rows[0]
            .id;
        handle.write_high(move |a| a.enqueue_manual_hook(manual_hook_id, target))?;
        match worker.events.recv_timeout(Duration::from_secs(5)) {
            Ok(HookWorkerEvent::Finished {
                hook_name,
                state,
                circuit_open,
                ..
            }) => {
                assert_eq!(hook_name, "Manual echo");
                assert_eq!(state, HookRunState::Done);
                assert!(
                    circuit_open,
                    "successful manual test must preserve open circuit state"
                );
            },
            other => anyhow::bail!("expected manual Finished event, got {other:?}"),
        }
        assert!(
            worker
                .events
                .recv_timeout(Duration::from_millis(300))
                .is_err(),
            "manual test completion must not resume automatic jobs"
        );

        // Explicit retry reopens the circuit and drains job #4.
        worker.retry();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)),
            Ok(HookWorkerEvent::Finished {
                circuit_open: false,
                ..
            })
        ));
        Ok(())
    }
}
