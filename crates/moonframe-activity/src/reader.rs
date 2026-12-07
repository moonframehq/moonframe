//! Read-only SQLite connection pool for [`crate::ActivityLog`].
//!
//! Disk-backed databases use strictly read-only connections
//! (`SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX`, `PRAGMA query_only = ON`)
//! so devtools inspection and idle miners never acquire write locks or contend
//! with the writer thread.

use {
    crate::{
        ActivityStats, DayCount, Error, Event, Query, Via,
        miners::AggregateRecord,
        schema::BUSY_TIMEOUT,
        tailor::{AgentRunKind, AgentRunRecord, Suggestion, SuggestionSize, SuggestionStatus},
    },
    rusqlite::{Connection, OpenFlags, OptionalExtension as _, TransactionBehavior, params},
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
        sync::Mutex,
    },
};

const MAX_IDLE_READERS: usize = 4;

pub(crate) enum Readers {
    // keep-sorted start
    Disk(DiskPool),
    Memory(Mutex<Connection>),
    // keep-sorted end
}

pub(crate) struct DiskPool {
    path: PathBuf,
    idle: Mutex<Vec<Connection>>,
}

impl Readers {
    pub(crate) fn open_disk(path: &Path) -> Result<Self, Error> {
        let initial = open_disk_read_only(path)?;
        let mut idle = Vec::with_capacity(MAX_IDLE_READERS);
        idle.push(initial);
        Ok(Self::Disk(DiskPool {
            path: path.to_owned(),
            idle: Mutex::new(idle),
        }))
    }

    pub(crate) fn open_memory(uri: &str) -> Result<Self, Error> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut connection =
            Connection::open_with_flags(uri, flags).map_err(|source| Error::Open {
                path: PathBuf::from(uri),
                source,
            })?;
        configure_read_only(&mut connection)?;
        Ok(Self::Memory(Mutex::new(connection)))
    }

    pub(crate) fn clear_idle(&self) {
        if let Self::Disk(pool) = self
            && let Ok(mut idle) = pool.idle.lock()
        {
            idle.clear();
        }
    }

    pub(crate) fn with_connection<T>(&self, op: impl FnOnce(&Connection) -> T) -> Option<T> {
        match self {
            Self::Disk(pool) => {
                let connection = pool.checkout()?;
                let result = op(&connection);
                pool.checkin(connection);
                Some(result)
            },
            Self::Memory(mutex) => {
                let connection = mutex.lock().ok()?;
                Some(op(&connection))
            },
        }
    }

    pub(crate) fn recent_events(&self, query: &Query) -> Vec<Event> {
        self.with_connection(|conn| query_events(conn, query))
            .unwrap_or_default()
    }

    /// Reads events chronologically since `since_ms` for a given `app` (for miners).
    pub(crate) fn events_since(&self, app: &str, since_ms: i64, limit: usize) -> Vec<Event> {
        self.with_connection(|conn| query_events_since(conn, app, since_ms, limit))
            .unwrap_or_default()
    }

    pub(crate) fn stats(&self, app: Option<&str>) -> ActivityStats {
        self.with_connection(|conn| query_stats(conn, app))
            .unwrap_or_default()
    }

    pub(crate) fn aggregates(&self, app: &str) -> Vec<AggregateRecord> {
        self.with_connection(|conn| query_aggregates(conn, app))
            .unwrap_or_default()
    }

    pub(crate) fn settings(&self) -> BTreeMap<String, String> {
        self.with_connection(query_settings).unwrap_or_default()
    }

    pub(crate) fn setting(&self, key: &str) -> Option<String> {
        self.with_connection(|conn| {
            conn.prepare_cached("SELECT value FROM tailor_settings WHERE key = ?1")
                .and_then(|mut stmt| {
                    stmt.query_row([key], |row| row.get::<_, String>(0))
                        .optional()
                })
                .ok()
                .flatten()
        })
        .flatten()
    }

    pub(crate) fn agent_runs(&self, limit: usize) -> Vec<AgentRunRecord> {
        self.with_connection(|conn| query_agent_runs(conn, limit))
            .unwrap_or_default()
    }

    pub(crate) fn suggestions(&self, app: Option<&str>, limit: usize) -> Vec<Suggestion> {
        self.with_connection(|conn| query_suggestions(conn, app, limit))
            .unwrap_or_default()
    }
}

impl DiskPool {
    fn checkout(&self) -> Option<Connection> {
        if let Ok(mut idle) = self.idle.lock()
            && let Some(connection) = idle.pop()
        {
            return Some(connection);
        }
        open_disk_read_only(&self.path)
            .inspect_err(|error| tracing::warn!("cannot open read-only activity conn: {error}"))
            .ok()
    }

    fn checkin(&self, connection: Connection) {
        if let Ok(mut idle) = self.idle.lock()
            && idle.len() < MAX_IDLE_READERS
        {
            idle.push(connection);
        }
    }
}

fn open_disk_read_only(path: &Path) -> Result<Connection, Error> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut connection =
        Connection::open_with_flags(path, flags).map_err(|source| Error::Open {
            path: path.to_owned(),
            source,
        })?;
    configure_read_only(&mut connection)?;
    Ok(connection)
}

fn configure_read_only(connection: &mut Connection) -> Result<(), Error> {
    connection.set_transaction_behavior(TransactionBehavior::Deferred);
    connection
        .busy_timeout(BUSY_TIMEOUT)
        .map_err(|source| Error::Migration { step: 0, source })?;
    connection
        .pragma_update(None, "query_only", "ON")
        .map_err(|source| Error::Migration { step: 0, source })?;
    Ok(())
}

fn row_to_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<Event> {
    let via_str: String = row.get(6)?;
    let fields_str: String = row.get(8)?;
    let msg_fields = if fields_str.is_empty() {
        Vec::new()
    } else {
        fields_str.split(',').map(str::to_owned).collect()
    };
    let dur_ms: Option<i64> = row.get(10)?;
    let frame_ms: Option<f64> = row.get(11)?;
    let count: i64 = row.get(12)?;
    Ok(Event {
        id: row.get(0)?,
        time_ms: row.get(1)?,
        app: row.get(2)?,
        module: row.get(3)?,
        instance: row.get(4)?,
        view_path: row.get(5)?,
        via: Via::parse(&via_str).unwrap_or(Via::System),
        msg_name: row.get(7)?,
        msg_fields,
        shortcut: row.get(9)?,
        dur_ms: dur_ms.and_then(|v| u32::try_from(v).ok()),
        frame_ms: frame_ms.map(|v| v as f32),
        count: u32::try_from(count).unwrap_or(1).max(1),
    })
}

fn query_events(conn: &Connection, query: &Query) -> Vec<Event> {
    let limit = i64::try_from(query.limit.clamp(1, 500)).unwrap_or(100);
    let sql = "SELECT id, time_ms, app, module, instance, view_path, via,
                      msg_name, msg_fields, shortcut, dur_ms, frame_ms, count
               FROM events
               WHERE (?1 IS NULL OR app = ?1)
                 AND (?2 IS NULL OR via = ?2)
                 AND (?3 IS NULL OR day = ?3)
                 AND (?4 IS NULL OR module = ?4)
               ORDER BY time_ms DESC, id DESC
               LIMIT ?5";
    let via = query.via.map(Via::as_str);
    let Ok(mut stmt) = conn.prepare_cached(sql) else {
        return Vec::new();
    };
    let rows = stmt.query_map(
        params![query.app, via, query.day, query.module, limit],
        row_to_event,
    );
    match rows {
        Ok(rows) => rows.filter_map(Result::ok).collect(),
        Err(_) => Vec::new(),
    }
}

fn query_events_since(conn: &Connection, app: &str, since_ms: i64, limit: usize) -> Vec<Event> {
    let limit = i64::try_from(limit.clamp(1, 50_000)).unwrap_or(10_000);
    // Read the NEWEST bounded window so busy apps never starve recent activity
    // behind older rows, then restore chronological order for miners.
    let sql = "SELECT id, time_ms, app, module, instance, view_path, via,
                      msg_name, msg_fields, shortcut, dur_ms, frame_ms, count
               FROM events
               WHERE app = ?1 AND time_ms >= ?2
               ORDER BY time_ms DESC, id DESC
               LIMIT ?3";
    let Ok(mut stmt) = conn.prepare_cached(sql) else {
        return Vec::new();
    };
    let rows = stmt.query_map(params![app, since_ms, limit], row_to_event);
    match rows {
        Ok(rows) => {
            let mut events: Vec<Event> = rows.filter_map(Result::ok).collect();
            events.reverse();
            events
        },
        Err(_) => Vec::new(),
    }
}

fn query_stats(conn: &Connection, app: Option<&str>) -> ActivityStats {
    let total_events: i64 = conn
        .prepare_cached("SELECT COALESCE(COUNT(*), 0) FROM events WHERE (?1 IS NULL OR app = ?1)")
        .and_then(|mut s| s.query_row([app], |r| r.get(0)))
        .unwrap_or(0);
    let slow_events: i64 = conn
        .prepare_cached(
            "SELECT COALESCE(COUNT(*), 0) FROM events
             WHERE (?1 IS NULL OR app = ?1) AND frame_ms IS NOT NULL",
        )
        .and_then(|mut s| s.query_row([app], |r| r.get(0)))
        .unwrap_or(0);
    let days = conn
        .prepare_cached(
            "SELECT day, COUNT(*) FROM events
             WHERE (?1 IS NULL OR app = ?1)
             GROUP BY day
             ORDER BY day DESC
             LIMIT 31",
        )
        .and_then(|mut stmt| {
            let rows = stmt.query_map([app], |row| {
                Ok(DayCount {
                    day: row.get(0)?,
                    count: u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                })
            })?;
            Ok(rows.filter_map(Result::ok).collect::<Vec<_>>())
        })
        .unwrap_or_default();
    ActivityStats {
        total_events: u64::try_from(total_events).unwrap_or(0),
        slow_events: u64::try_from(slow_events).unwrap_or(0),
        dropped_events: 0,
        days,
    }
}

fn query_aggregates(conn: &Connection, app: &str) -> Vec<AggregateRecord> {
    let sql = "SELECT key, kind, app, payload, updated_at
               FROM aggregates
               WHERE app = ?1
               ORDER BY updated_at DESC";
    let Ok(mut stmt) = conn.prepare_cached(sql) else {
        return Vec::new();
    };
    let rows = stmt.query_map([app], |row| {
        Ok(AggregateRecord {
            key: row.get(0)?,
            kind: row.get(1)?,
            app: row.get(2)?,
            payload: row.get(3)?,
            updated_at: row.get(4)?,
        })
    });
    match rows {
        Ok(rows) => rows.filter_map(Result::ok).collect(),
        Err(_) => Vec::new(),
    }
}

fn query_settings(conn: &Connection) -> BTreeMap<String, String> {
    let Ok(mut stmt) = conn.prepare_cached("SELECT key, value FROM tailor_settings") else {
        return BTreeMap::new();
    };
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    });
    match rows {
        Ok(rows) => rows.filter_map(Result::ok).collect(),
        Err(_) => BTreeMap::new(),
    }
}

fn query_agent_runs(conn: &Connection, limit: usize) -> Vec<AgentRunRecord> {
    let limit = i64::try_from(limit.clamp(1, 200)).unwrap_or(50);
    let sql = "SELECT id, kind, app, agent, model, started_at, finished_at,
                      status, exact_input, summary, acp_run_id
               FROM agent_runs
               ORDER BY started_at DESC
               LIMIT ?1";
    let Ok(mut stmt) = conn.prepare_cached(sql) else {
        return Vec::new();
    };
    let rows = stmt.query_map([limit], |row| {
        let kind_str: String = row.get(1)?;
        Ok(AgentRunRecord {
            id: row.get(0)?,
            kind: AgentRunKind::parse(&kind_str).unwrap_or(AgentRunKind::Writer),
            app: row.get(2)?,
            agent: row.get(3)?,
            model: row.get(4)?,
            started_at: row.get(5)?,
            finished_at: row.get(6)?,
            status: row.get(7)?,
            exact_input: row.get(8)?,
            summary: row.get(9)?,
            acp_run_id: row.get(10)?,
        })
    });
    match rows {
        Ok(rows) => rows.filter_map(Result::ok).collect(),
        Err(_) => Vec::new(),
    }
}

fn query_suggestions(conn: &Connection, app: Option<&str>, limit: usize) -> Vec<Suggestion> {
    let limit = i64::try_from(limit.clamp(1, 200)).unwrap_or(50);
    let sql = "SELECT id, memory_name, app, title, observed, change_summary, size,
                      signal_key, baseline_rate, acp_run_id, before_shot, after_shot,
                      status, created_at, applied_at, measured_at, outcome
               FROM suggestions
               WHERE (?1 IS NULL OR app = ?1)
               ORDER BY created_at DESC
               LIMIT ?2";
    let Ok(mut stmt) = conn.prepare_cached(sql) else {
        return Vec::new();
    };
    let rows = stmt.query_map(params![app, limit], |row| {
        let size_str: String = row.get(6)?;
        let status_str: String = row.get(12)?;
        Ok(Suggestion {
            id: row.get(0)?,
            memory_name: row.get(1)?,
            app: row.get(2)?,
            title: row.get(3)?,
            observed: row.get(4)?,
            change_summary: row.get(5)?,
            size: SuggestionSize::parse(&size_str).unwrap_or(SuggestionSize::Larger),
            signal_key: row.get(7)?,
            baseline_rate: row.get(8)?,
            acp_run_id: row.get(9)?,
            before_shot: row.get(10)?,
            after_shot: row.get(11)?,
            status: SuggestionStatus::parse(&status_str).unwrap_or(SuggestionStatus::Pending),
            created_at: row.get(13)?,
            applied_at: row.get(14)?,
            measured_at: row.get(15)?,
            outcome: row.get(16)?,
        })
    });
    match rows {
        Ok(rows) => rows.filter_map(Result::ok).collect(),
        Err(_) => Vec::new(),
    }
}
