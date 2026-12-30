//! Dedicated coalescing SQLite writer thread for `activity.sqlite`.
//!
//! Hot-path interaction events enter via a bounded `sync_channel` using
//! non-blocking `try_send`: the main thread never waits on disk or locks, and
//! drops events (incrementing a counter) if the writer ever falls behind.
//! Adjacent `Scroll` and `Type` events within [`COALESCE_WINDOW_MS`] collapse
//! into one row with summed `count`.

use {
    crate::{
        Error, Event, RETENTION_DAYS, Via,
        miners::AggregateRecord,
        schema::BUSY_TIMEOUT,
        tailor::{AgentRunRecord, Suggestion},
    },
    moonkit_sqlite::CheckpointMode,
    rusqlite::{Connection, TransactionBehavior, params},
    std::{
        path::PathBuf,
        sync::{
            Arc, Condvar, Mutex, PoisonError,
            atomic::{AtomicU64, Ordering},
            mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError},
        },
        thread::{self, JoinHandle},
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    },
};

/// Bounded capacity for the activity channel. High enough to absorb bursts
/// without blocking; full channels drop events rather than stall a frame.
pub(crate) const CHANNEL_CAPACITY: usize = 4096;
/// Adjacent `Scroll` or `Type` events within this window coalesce into one row.
pub(crate) const COALESCE_WINDOW_MS: i64 = 2_000;
/// Wait this long after going idle before running a passive WAL checkpoint.
const IDLE_CHECKPOINT_DELAY: Duration = Duration::from_millis(250);
/// Trigger a passive WAL checkpoint once the WAL reaches 3 MiB.
const WAL_CHECKPOINT_BYTES: u64 = 3 * 1024 * 1024;
/// Bounded wait when [`crate::ActivityLog`] is dropped so shutdown never hangs.
pub(crate) const DROP_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);
/// Milliseconds in one UTC day.
pub(crate) const DAY_MS: i64 = 86_400_000;

pub(crate) enum Write {
    // keep-sorted start
    Flush(Sender<()>),
    ForgetAll,
    ForgetDay(i64),
    PruneBefore(i64),
    Record(Event),
    SaveAggregates(Vec<AggregateRecord>),
    SaveSetting(String, String),
    UpsertAgentRun(AgentRunRecord),
    UpsertSuggestion(Suggestion),
    // keep-sorted end
}

struct ShutdownState {
    finished: Mutex<bool>,
    done: Condvar,
}

pub(crate) struct Writer {
    sender: Option<SyncSender<Write>>,
    dropped: Arc<AtomicU64>,
    shutdown: Arc<ShutdownState>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    pub(crate) fn start(connection: Connection) -> Result<Self, Error> {
        connection
            .busy_timeout(BUSY_TIMEOUT)
            .map_err(|source| Error::Migration { step: 0, source })?;
        connection
            .pragma_update(None, "synchronous", "NORMAL")
            .map_err(|source| Error::Migration { step: 0, source })?;
        let (sender, writes) = mpsc::sync_channel(CHANNEL_CAPACITY);
        let dropped = Arc::new(AtomicU64::new(0));
        let shutdown = Arc::new(ShutdownState {
            finished: Mutex::new(false),
            done: Condvar::new(),
        });
        let worker_shutdown = Arc::clone(&shutdown);
        let thread = thread::Builder::new()
            .name("activity-writer".into())
            .spawn(move || run_writer(connection, &writes, &worker_shutdown))
            .map_err(Error::Thread)?;
        Ok(Self {
            sender: Some(sender),
            dropped,
            shutdown,
            thread: Some(thread),
        })
    }

    /// Non-blocking hot-path enqueue. Drops the event if the channel is full.
    #[inline]
    pub(crate) fn try_record(&self, event: Event) -> bool {
        let Some(sender) = &self.sender else {
            return false;
        };
        match sender.try_send(Write::Record(event)) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                false
            },
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// Reliable enqueue for non-hot-path control operations (settings, forget,
    /// miner aggregates, agent run logs, suggestions).
    pub(crate) fn send_control(&self, write: Write) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(write);
        }
    }

    pub(crate) fn flush(&self) {
        let Some(sender) = &self.sender else {
            return;
        };
        let (done, wait) = mpsc::channel();
        if sender.send(Write::Flush(done)).is_ok() {
            let _ = wait.recv();
        }
    }

    pub(crate) fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    pub(crate) fn shutdown(&mut self, timeout: Duration) -> bool {
        self.sender.take();
        let deadline = Instant::now() + timeout;
        let mut finished = self
            .shutdown
            .finished
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while !*finished {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (guard, wait) = self
                .shutdown
                .done
                .wait_timeout(finished, remaining)
                .unwrap_or_else(PoisonError::into_inner);
            finished = guard;
            if wait.timed_out() {
                break;
            }
        }
        let completed = *finished;
        drop(finished);
        if let Some(handle) = self.thread.take() {
            if completed {
                let _ = handle.join();
            } else {
                tracing::warn!(
                    timeout_ms = timeout.as_millis(),
                    "activity writer did not finish within shutdown timeout; detaching"
                );
            }
        }
        completed
    }
}

/// Tracks the last committed `Scroll`/`Type` row so bursts spanning batches
/// can coalesce by updating that row in place rather than inserting spam.
struct LastBurst {
    row_id: i64,
    time_ms: i64,
    app: String,
    module: String,
    instance: Option<String>,
    via: Via,
    msg_name: String,
}

impl LastBurst {
    fn matches(&self, event: &Event) -> bool {
        matches!(event.via, Via::Scroll | Via::Type)
            && self.via == event.via
            && event.time_ms.saturating_sub(self.time_ms) <= COALESCE_WINDOW_MS
            && event.time_ms >= self.time_ms
            && self.time_ms.div_euclid(DAY_MS) == event.time_ms.div_euclid(DAY_MS)
            && self.app == event.app
            && self.module == event.module
            && self.instance == event.instance
            && self.msg_name == event.msg_name
    }
}

fn run_writer(mut connection: Connection, writes: &Receiver<Write>, shutdown: &ShutdownState) {
    if let Err(error) = connection.pragma_update(None, "wal_autocheckpoint", 0i64) {
        tracing::warn!("could not disable wal_autocheckpoint on activity writer: {error}");
    }
    let wal_path = connection
        .path()
        .filter(|path| !path.is_empty())
        .map(|path| PathBuf::from(format!("{path}-wal")));

    // Enforce 30-day raw event retention on startup.
    let mut last_prune_day = current_day();
    prune_before(&connection, cutoff_ms(RETENTION_DAYS));

    let mut dirty_commits = 0u64;
    let mut last_burst: Option<LastBurst> = None;

    loop {
        let first = if dirty_commits > 0 && wal_path.is_some() {
            match writes.recv_timeout(IDLE_CHECKPOINT_DELAY) {
                Ok(write) => write,
                Err(RecvTimeoutError::Timeout) => {
                    let _ = moonkit_sqlite::checkpoint(&connection, CheckpointMode::Passive);
                    dirty_commits = 0;
                    continue;
                },
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match writes.recv() {
                Ok(write) => write,
                Err(_) => break,
            }
        };

        let mut batch = Vec::with_capacity(32);
        let mut flushes = Vec::new();
        for item in std::iter::once(first).chain(writes.try_iter()) {
            match item {
                Write::Flush(answer) => flushes.push(answer),
                other => batch.push(other),
            }
        }

        if !batch.is_empty() {
            let today = current_day();
            if today > last_prune_day {
                last_prune_day = today;
                batch.push(Write::PruneBefore(cutoff_ms(RETENTION_DAYS)));
            }
            if apply_batch(&mut connection, batch, &mut last_burst) {
                dirty_commits = dirty_commits.saturating_add(1);
                if let Some(path) = &wal_path
                    && dirty_commits.is_multiple_of(8)
                    && wal_len(path) >= WAL_CHECKPOINT_BYTES
                {
                    let _ = moonkit_sqlite::checkpoint(&connection, CheckpointMode::Passive);
                    dirty_commits = 0;
                }
            }
        }

        for answer in flushes {
            let _ = answer.send(());
        }
    }

    if wal_path.is_some()
        && moonkit_sqlite::checkpoint(&connection, CheckpointMode::Truncate).is_err()
    {
        let _ = moonkit_sqlite::checkpoint(&connection, CheckpointMode::Passive);
    }

    let mut finished = shutdown
        .finished
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    *finished = true;
    shutdown.done.notify_all();
}

fn apply_batch(
    connection: &mut Connection,
    batch: Vec<Write>,
    last_burst: &mut Option<LastBurst>,
) -> bool {
    // Coalesce adjacent Scroll/Type events in-memory before hitting SQLite.
    let mut coalesced: Vec<Write> = Vec::with_capacity(batch.len());
    for item in batch {
        match item {
            Write::Record(event) => {
                if matches!(event.via, Via::Scroll | Via::Type)
                    && let Some(Write::Record(prev)) = coalesced.last_mut()
                    && prev.via == event.via
                    && event.time_ms.saturating_sub(prev.time_ms) <= COALESCE_WINDOW_MS
                    && event.time_ms >= prev.time_ms
                    && prev.time_ms.div_euclid(DAY_MS) == event.time_ms.div_euclid(DAY_MS)
                    && prev.app == event.app
                    && prev.module == event.module
                    && prev.instance == event.instance
                    && prev.msg_name == event.msg_name
                {
                    prev.count = prev.count.saturating_add(event.count.max(1));
                    prev.time_ms = event.time_ms;
                    if let Some(frame_ms) = event.frame_ms {
                        prev.frame_ms = Some(prev.frame_ms.map_or(frame_ms, |p| p.max(frame_ms)));
                    }
                } else {
                    coalesced.push(Write::Record(event));
                }
            },
            other => coalesced.push(other),
        }
    }

    let tx = match connection.transaction_with_behavior(TransactionBehavior::Immediate) {
        Ok(tx) => tx,
        Err(error) => {
            tracing::warn!("activity writer cannot begin transaction: {error}");
            return false;
        },
    };

    for item in coalesced {
        match item {
            Write::Record(event) => {
                if let Some(prev) = last_burst.as_mut()
                    && prev.matches(&event)
                {
                    let updated = tx.execute(
                        "UPDATE events
                         SET count = count + ?1,
                             time_ms = ?2,
                             frame_ms = CASE
                                 WHEN ?3 IS NULL THEN frame_ms
                                 WHEN frame_ms IS NULL THEN ?3
                                 WHEN ?3 > frame_ms THEN ?3
                                 ELSE frame_ms
                             END
                         WHERE id = ?4",
                        params![
                            i64::from(event.count.max(1)),
                            event.time_ms,
                            event.frame_ms.map(f64::from),
                            prev.row_id
                        ],
                    );
                    if matches!(updated, Ok(1)) {
                        prev.time_ms = event.time_ms;
                        continue;
                    }
                    *last_burst = None;
                }
                let day = event.time_ms.div_euclid(DAY_MS);
                let fields = event.msg_fields.join(",");
                let inserted = tx.execute(
                    "INSERT INTO events (
                        time_ms, day, app, module, instance, view_path, via,
                        msg_name, msg_fields, shortcut, dur_ms, frame_ms, count
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![
                        event.time_ms,
                        day,
                        event.app,
                        event.module,
                        event.instance,
                        event.view_path,
                        event.via.as_str(),
                        event.msg_name,
                        fields,
                        event.shortcut,
                        event.dur_ms.map(i64::from),
                        event.frame_ms.map(f64::from),
                        i64::from(event.count.max(1)),
                    ],
                );
                match inserted {
                    Ok(_) => {
                        if matches!(event.via, Via::Scroll | Via::Type) {
                            *last_burst = Some(LastBurst {
                                row_id: tx.last_insert_rowid(),
                                time_ms: event.time_ms,
                                app: event.app,
                                module: event.module,
                                instance: event.instance,
                                via: event.via,
                                msg_name: event.msg_name,
                            });
                        } else {
                            *last_burst = None;
                        }
                    },
                    Err(error) => tracing::warn!("activity insert failed: {error}"),
                }
            },
            Write::ForgetDay(day) => {
                *last_burst = None;
                if let Err(error) = tx.execute("DELETE FROM events WHERE day = ?1", [day]) {
                    tracing::warn!("activity forget day {day} failed: {error}");
                }
            },
            Write::ForgetAll => {
                *last_burst = None;
                if let Err(error) = tx.execute("DELETE FROM events", []) {
                    tracing::warn!("activity forget all failed: {error}");
                }
            },
            Write::PruneBefore(cutoff_ms) => {
                if let Err(error) = tx.execute("DELETE FROM events WHERE time_ms < ?1", [cutoff_ms])
                {
                    tracing::warn!("activity retention prune failed: {error}");
                }
            },
            Write::SaveAggregates(records) => {
                for record in records {
                    if let Err(error) = tx.execute(
                        "INSERT INTO aggregates (key, kind, app, payload, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT(key) DO UPDATE SET
                             kind = excluded.kind,
                             app = excluded.app,
                             payload = excluded.payload,
                             updated_at = excluded.updated_at",
                        params![
                            record.key,
                            record.kind,
                            record.app,
                            record.payload,
                            record.updated_at,
                        ],
                    ) {
                        tracing::warn!("activity save aggregate failed: {error}");
                    }
                }
            },
            Write::SaveSetting(key, value) => {
                let now = now_ms();
                if let Err(error) = tx.execute(
                    "INSERT INTO tailor_settings (key, value, updated_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(key) DO UPDATE SET
                         value = excluded.value,
                         updated_at = excluded.updated_at",
                    params![key, value, now],
                ) {
                    tracing::warn!("activity save setting `{key}` failed: {error}");
                }
            },
            Write::UpsertAgentRun(run) => {
                if let Err(error) = tx.execute(
                    "INSERT INTO agent_runs (
                        id, kind, app, agent, model, started_at, finished_at,
                        status, exact_input, summary, acp_run_id
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                    ON CONFLICT(id) DO UPDATE SET
                        model = excluded.model,
                        finished_at = excluded.finished_at,
                        status = excluded.status,
                        exact_input = excluded.exact_input,
                        summary = excluded.summary,
                        acp_run_id = COALESCE(excluded.acp_run_id, agent_runs.acp_run_id)",
                    params![
                        run.id,
                        run.kind.as_str(),
                        run.app,
                        run.agent,
                        run.model,
                        run.started_at,
                        run.finished_at,
                        run.status,
                        run.exact_input,
                        run.summary,
                        run.acp_run_id,
                    ],
                ) {
                    tracing::warn!("activity upsert agent run failed: {error}");
                }
            },
            Write::UpsertSuggestion(suggestion) => {
                if let Err(error) = tx.execute(
                    "INSERT INTO suggestions (
                        id, memory_name, app, title, observed, change_summary, size,
                        signal_key, baseline_rate, acp_run_id, before_shot, after_shot,
                        status, created_at, applied_at, measured_at, outcome
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                    ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        observed = excluded.observed,
                        change_summary = excluded.change_summary,
                        acp_run_id = excluded.acp_run_id,
                        before_shot = COALESCE(excluded.before_shot, suggestions.before_shot),
                        after_shot = COALESCE(excluded.after_shot, suggestions.after_shot),
                        status = excluded.status,
                        applied_at = excluded.applied_at,
                        measured_at = COALESCE(excluded.measured_at, suggestions.measured_at),
                        outcome = excluded.outcome",
                    params![
                        suggestion.id,
                        suggestion.memory_name,
                        suggestion.app,
                        suggestion.title,
                        suggestion.observed,
                        suggestion.change_summary,
                        suggestion.size.as_str(),
                        suggestion.signal_key,
                        suggestion.baseline_rate,
                        suggestion.acp_run_id,
                        suggestion.before_shot,
                        suggestion.after_shot,
                        suggestion.status.as_str(),
                        suggestion.created_at,
                        suggestion.applied_at,
                        suggestion.measured_at,
                        suggestion.outcome,
                    ],
                ) {
                    tracing::warn!("activity upsert suggestion failed: {error}");
                }
            },
            Write::Flush(_) => {},
        }
    }

    match tx.commit() {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!("activity commit failed: {error}");
            false
        },
    }
}

fn prune_before(connection: &Connection, cutoff_ms: i64) {
    if let Err(error) = connection.execute("DELETE FROM events WHERE time_ms < ?1", [cutoff_ms]) {
        tracing::warn!("startup activity prune failed: {error}");
    }
}

fn wal_len(path: &PathBuf) -> u64 {
    std::fs::metadata(path).map_or(0, |meta| meta.len())
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

fn current_day() -> i64 {
    now_ms().div_euclid(DAY_MS)
}

pub(crate) fn cutoff_ms(retention_days: i64) -> i64 {
    now_ms().saturating_sub(retention_days.saturating_mul(DAY_MS))
}
