//! SQLite schema, migrations, and WAL cold-open setup for `activity.sqlite`.
//!
//! Follows the `moonframe-store` migration discipline: numbered SQL steps
//! recorded in `PRAGMA user_version`. A database created by a newer app
//! version is opened read-only rather than modified underneath it.

use {
    crate::Error,
    moonkit_sqlite::{Retry, WalRequest},
    rusqlite::{Connection, TransactionBehavior},
    std::time::Duration,
};

/// SQLite busy timeout used for normal reads, writes, and migrations.
pub(crate) const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// Deadline for retrying `SQLITE_BUSY` / `SQLITE_LOCKED` during cold WAL open.
const WAL_OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// Sleep between retries when racing on simultaneous cold WAL open.
const WAL_RETRY_DELAY: Duration = Duration::from_millis(5);

/// Schema migrations, applied in order. Only append; never alter shipped steps.
pub const MIGRATIONS: &[&str] = &[
    // 1: raw interaction events (30-day retention). Stores action names and
    // top-level field *names* only, never field values or user content.
    "CREATE TABLE events (
        id         INTEGER PRIMARY KEY AUTOINCREMENT,
        time_ms    INTEGER NOT NULL,
        day        INTEGER NOT NULL,
        app        TEXT NOT NULL,
        module     TEXT NOT NULL,
        instance   TEXT,
        view_path  TEXT,
        via        TEXT NOT NULL,
        msg_name   TEXT NOT NULL,
        msg_fields TEXT NOT NULL DEFAULT '',
        shortcut   TEXT,
        dur_ms     INTEGER,
        frame_ms   REAL,
        count      INTEGER NOT NULL DEFAULT 1
    );
    CREATE INDEX idx_events_time ON events (time_ms DESC);
    CREATE INDEX idx_events_day ON events (day);
    CREATE INDEX idx_events_app_msg ON events (app, module, msg_name);",
    // 2: durable miner aggregates, kept beyond raw event retention.
    "CREATE TABLE aggregates (
        key        TEXT PRIMARY KEY,
        kind       TEXT NOT NULL,
        app        TEXT NOT NULL,
        payload    TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE INDEX idx_aggregates_kind ON aggregates (app, kind);",
    // 3: per-app Tailor settings and explicit agent-run consent (section 1.5).
    "CREATE TABLE tailor_settings (
        key        TEXT PRIMARY KEY,
        value      TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    );",
    // 4: audit log of writer/proposer agent runs with the exact input sent.
    "CREATE TABLE agent_runs (
        id          TEXT PRIMARY KEY,
        kind        TEXT NOT NULL,
        app         TEXT NOT NULL,
        agent       TEXT NOT NULL,
        model       TEXT NOT NULL,
        started_at  INTEGER NOT NULL,
        finished_at INTEGER,
        status      TEXT NOT NULL,
        exact_input TEXT NOT NULL,
        summary     TEXT,
        acp_run_id  TEXT
    );
    CREATE INDEX idx_agent_runs_started ON agent_runs (started_at DESC);",
    // 5: Tailor improvement suggestions and outcome tracking (section 3).
    "CREATE TABLE suggestions (
        id             TEXT PRIMARY KEY,
        memory_name    TEXT NOT NULL,
        app            TEXT NOT NULL,
        title          TEXT NOT NULL,
        observed       TEXT NOT NULL,
        change_summary TEXT NOT NULL,
        size           TEXT NOT NULL,
        signal_key     TEXT NOT NULL,
        baseline_rate  REAL NOT NULL,
        acp_run_id     TEXT,
        before_shot    TEXT,
        after_shot     TEXT,
        status         TEXT NOT NULL,
        created_at     INTEGER NOT NULL,
        measured_at    INTEGER,
        outcome        TEXT
    );
    CREATE INDEX idx_suggestions_status ON suggestions (app, status, created_at DESC);",
    // 6: record when a suggestion was actually applied (separate from draft creation).
    "ALTER TABLE suggestions ADD COLUMN applied_at INTEGER;",
];

/// Configures WAL mode and runs any pending migrations.
///
/// Returns `Ok(true)` when the database was written by a newer app version
/// (`user_version > MIGRATIONS.len()`), signalling callers to open read-only.
pub(crate) fn prepare(connection: &mut Connection, wal: bool) -> Result<bool, Error> {
    connection
        .busy_timeout(BUSY_TIMEOUT)
        .map_err(|source| Error::Migration { step: 0, source })?;
    if wal {
        let retry = Retry::fixed(WAL_OPEN_TIMEOUT, WAL_RETRY_DELAY)?;
        moonkit_sqlite::enable_wal(connection, WalRequest::Direct, retry)?;
    }
    let version = read_user_version(connection)?;
    if version > MIGRATIONS.len() {
        return Ok(true);
    }
    if version == MIGRATIONS.len() {
        return Ok(false);
    }
    let tx = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|source| Error::Migration { step: 0, source })?;
    let current = read_user_version(&tx)?;
    if current > MIGRATIONS.len() {
        return Ok(true);
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let step = index + 1;
        tx.execute_batch(sql)
            .map_err(|source| Error::Migration { step, source })?;
        tx.pragma_update(None, "user_version", step as i64)
            .map_err(|source| Error::Migration { step, source })?;
    }
    tx.commit()
        .map_err(|source| Error::Migration { step: 0, source })?;
    Ok(false)
}

fn read_user_version(connection: &Connection) -> Result<usize, Error> {
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|source| Error::Migration { step: 0, source })?;
    Ok(usize::try_from(version).unwrap_or(0))
}

impl From<moonkit_sqlite::Error> for Error {
    fn from(error: moonkit_sqlite::Error) -> Self {
        match error {
            moonkit_sqlite::Error::Sqlite(source) => Error::Migration { step: 0, source },
            other => Error::Wal(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        crate::{Error, schema::prepare},
        rusqlite::{Connection, ErrorCode, OpenFlags},
    };

    #[test]
    fn wal_failure_preserves_the_migration_step_and_sqlite_code()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("activity.sqlite");
        Connection::open(&file)?.execute_batch("CREATE TABLE original (v INTEGER)")?;
        let mut db = Connection::open_with_flags(&file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let Err(Error::Migration { step: 0, source }) = prepare(&mut db, true) else {
            panic!("expected WAL setup to fail on the read-only file");
        };
        assert_eq!(source.sqlite_error_code(), Some(ErrorCode::ReadOnly));
        Ok(())
    }
}
