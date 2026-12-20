//! Dedicated background thread draining `ai_hook_queue`.
//!
//! Woken by [`ArchiveWriterHandle::subscribe`] whenever a write commits (zero
//! idle polling). Stops promptly on drop without blocking application exit.
use {
    super::{execute_job, resolve_runner},
    moonmail_search::SqliteIndex,
    moonmail_store::{Archive, ArchiveWriterHandle, SpamSieveScope},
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

#[derive(Clone, Debug)]
pub enum HookWorkerEvent {
    Finished {
        hook_name: String,
        state: String,
        wrote_mail: bool,
    },
    CircuitBroken(String),
}

pub struct Worker {
    wake: mpsc::Sender<()>,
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
            let _ = wake_sub.send(());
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
        let _ = wake.send(());
        Ok(Self {
            wake,
            stop,
            writer,
            subscription,
            events,
        })
    }

    pub fn wake(&self) {
        let _ = self.wake.send(());
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.writer.unsubscribe(self.subscription);
        let _ = self.wake.send(());
    }
}

fn run_loop(
    root: &Path,
    writer: &ArchiveWriterHandle,
    moonmail_bin: &Path,
    inbox: &mpsc::Receiver<()>,
    outbox: &mpsc::Sender<HookWorkerEvent>,
    stop: &AtomicBool,
) {
    let mut consecutive_failures: u32 = 0;
    let mut circuit_open = false;
    let mut waiting_for_index = false;

    while !stop.load(Ordering::Acquire) {
        let wake = if waiting_for_index {
            match inbox.recv_timeout(Duration::from_secs(2)) {
                Ok(()) => Ok(()),
                Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
                Err(mpsc::RecvTimeoutError::Disconnected) => Err(()),
            }
        } else {
            inbox.recv().map_err(|_| ())
        };
        if wake.is_err() {
            return;
        }
        // Coalesce bursts of commits.
        for _ in inbox.try_iter() {}
        // Explicit wake resets an open circuit.
        if !waiting_for_index && circuit_open {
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
                            a.record_hook_skip(&job_clone, "skipped", "Outside smart mailbox")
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
                            a.record_hook_skip(&job_clone, "skipped", &reason)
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
                        let run_id =
                            a.start_ai_hook_run(&job_clone, &job_clone.hook.runner, "none")?;
                        a.finish_ai_hook_run(run_id, "failed", None, &msg_clone, None)
                    });
                    if !job.manual {
                        consecutive_failures += 1;
                    }
                    let _ = outbox.send(HookWorkerEvent::Finished {
                        hook_name: job.hook.name.clone(),
                        state: "failed".into(),
                        wrote_mail: false,
                    });
                    if consecutive_failures >= CIRCUIT_BREAKER_LIMIT {
                        circuit_open = true;
                        let _ = outbox.send(HookWorkerEvent::CircuitBroken(msg));
                        break;
                    }
                    continue;
                },
            };

            let wrote_profile = job.hook.profile != moonmail_store::HookProfile::ReadOnly;
            match execute_job(root, writer, &job, &runner, moonmail_bin) {
                Ok(state) => {
                    if state == "done" || state == "skipped" || state == "rate_limited" {
                        consecutive_failures = 0;
                    } else if !job.manual {
                        consecutive_failures += 1;
                    }
                    let _ = outbox.send(HookWorkerEvent::Finished {
                        hook_name: job.hook.name.clone(),
                        state: state.clone(),
                        wrote_mail: wrote_profile && state == "done",
                    });
                    if consecutive_failures >= CIRCUIT_BREAKER_LIMIT {
                        circuit_open = true;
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
                    }
                    if consecutive_failures >= CIRCUIT_BREAKER_LIMIT {
                        circuit_open = true;
                        let _ = outbox.send(HookWorkerEvent::CircuitBroken(msg));
                        break;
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

#[cfg(test)]
mod tests {
    use {
        super::*,
        moonmail_core::MailRepository,
        moonmail_store::{AiHook, ArchiveWriter, FileBlobs, HookMailScope, HookProfile},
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
            } => {
                assert_eq!(hook_name, "Echo command");
                assert_eq!(state, "done");
                assert!(!wrote_mail);
            },
            HookWorkerEvent::CircuitBroken(err) => anyhow::bail!("unexpected circuit break: {err}"),
        }
        drop(worker);

        let runs = Archive::open_read_only(dir.path())?.message_hook_runs(target, 5)?;
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].state, "done");
        assert_eq!(runs[0].summary, "Handled by shell command");
        Ok(())
    }
}
