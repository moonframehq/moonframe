//! SQLite-backed storage for `moonframe-collections`: numbered migrations,
//! WAL mode, strictly read-only reader connections (`SQLITE_OPEN_READ_ONLY`,
//! `PRAGMA query_only = ON`), and a dedicated writer thread.

use {
    crate::model::{
        MAX_PUBLISH_ITEMS, MAX_RECORDS_PER_NAMESPACE, Patch, Put, Query, Record, validate_data,
        validate_id, validate_kind, validate_status, validate_storage_namespace, validate_tags,
        validate_title,
    },
    rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, TransactionBehavior, params},
    serde_json::{Map, Value},
    std::{
        path::{Path, PathBuf},
        sync::{
            Mutex, PoisonError,
            atomic::{AtomicU64, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    },
};

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const WAL_OPEN_TIMEOUT: Duration = Duration::from_secs(10);
const WAL_RETRY_DELAY: Duration = Duration::from_millis(5);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

/// Schema migrations in order. Only ever append.
pub const MIGRATIONS: &[&str] = &["CREATE TABLE records (
        namespace  TEXT NOT NULL,
        id         TEXT NOT NULL,
        kind       TEXT NOT NULL,
        parent     TEXT,
        title      TEXT NOT NULL,
        status     TEXT,
        tags       TEXT NOT NULL,
        data       TEXT NOT NULL,
        updated_at INTEGER NOT NULL,
        PRIMARY KEY (namespace, id)
    );
    CREATE INDEX idx_records_ns_kind ON records (namespace, kind, updated_at DESC);
    CREATE INDEX idx_records_ns_parent ON records (namespace, parent, updated_at DESC);
    CREATE TABLE namespaces (
        namespace  TEXT PRIMARY KEY,
        revision   INTEGER NOT NULL DEFAULT 0,
        updated_at INTEGER NOT NULL
    );"];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot create {path}: {source}")]
    Folder {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot open collections database {path}: {source}")]
    Open {
        path: PathBuf,
        source: rusqlite::Error,
    },
    #[error("migration {step} failed: {source}")]
    Migration {
        step: usize,
        source: rusqlite::Error,
    },
    #[error("cannot start writer thread: {0}")]
    Thread(std::io::Error),
}

enum Op {
    Put {
        namespace: String,
        put: Put,
        reply: mpsc::Sender<Result<(Record, u64), String>>,
    },
    Patch {
        namespace: String,
        patch: Patch,
        reply: mpsc::Sender<Result<(Record, u64), String>>,
    },
    Delete {
        namespace: String,
        id: String,
        reply: mpsc::Sender<Result<(bool, u64), String>>,
    },
    Shutdown(mpsc::Sender<()>),
}

enum Source {
    Disk(PathBuf),
    Memory(String),
}

impl Source {
    fn open_readonly(&self) -> Result<Connection, String> {
        let conn = match self {
            Self::Disk(path) => Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            ),
            Self::Memory(uri) => Connection::open_with_flags(
                uri,
                OpenFlags::SQLITE_OPEN_READ_ONLY
                    | OpenFlags::SQLITE_OPEN_URI
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            ),
        }
        .map_err(|e| format!("open reader: {e}"))?;
        conn.busy_timeout(BUSY_TIMEOUT)
            .map_err(|e| format!("busy_timeout: {e}"))?;
        conn.pragma_update(None, "query_only", "ON")
            .map_err(|e| format!("query_only: {e}"))?;
        Ok(conn)
    }
}

pub struct Store {
    source: Source,
    readers: Mutex<Vec<Connection>>,
    writer: Option<Writer>,
}

struct Writer {
    tx: mpsc::Sender<Op>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Writer {
    fn start(mut conn: Connection) -> Result<Self, Error> {
        let (tx, rx) = mpsc::channel::<Op>();
        let thread = thread::Builder::new()
            .name("collections-writer".into())
            .spawn(move || {
                while let Ok(op) = rx.recv() {
                    match op {
                        Op::Put {
                            namespace,
                            put,
                            reply,
                        } => {
                            let _ = reply.send(exec_put(&mut conn, &namespace, put));
                        },
                        Op::Patch {
                            namespace,
                            patch,
                            reply,
                        } => {
                            let _ = reply.send(exec_patch(&mut conn, &namespace, patch));
                        },
                        Op::Delete {
                            namespace,
                            id,
                            reply,
                        } => {
                            let _ = reply.send(exec_delete(&mut conn, &namespace, &id));
                        },
                        Op::Shutdown(done) => {
                            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
                            let _ = done.send(());
                            break;
                        },
                    }
                }
            })
            .map_err(Error::Thread)?;
        Ok(Self {
            tx,
            thread: Some(thread),
        })
    }

    fn shutdown(&mut self) {
        let (done_tx, done_rx) = mpsc::channel();
        let _ = self.tx.send(Op::Shutdown(done_tx));
        if done_rx.recv_timeout(SHUTDOWN_TIMEOUT).is_ok() {
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        } else {
            tracing::warn!("collections writer did not finish within {SHUTDOWN_TIMEOUT:?}");
            let _ = self.thread.take();
        }
    }
}

static NEXT_MEM: AtomicU64 = AtomicU64::new(0);
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// One page of matching records from [`Store::list`].
#[derive(Clone, Debug)]
pub struct ListPage {
    pub records: Vec<Record>,
    pub revision: u64,
    pub has_more: bool,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, Error> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| Error::Folder {
                path: parent.to_owned(),
                source,
            })?;
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut conn = Connection::open_with_flags(path, flags).map_err(|source| Error::Open {
            path: path.to_owned(),
            source,
        })?;
        let newer = prepare(&mut conn, true)?;
        let source = Source::Disk(path.to_owned());
        if newer {
            tracing::warn!(
                "{} was written by a newer app; opening collections read-only",
                path.display()
            );
            drop(conn);
            return Ok(Self {
                source,
                readers: Mutex::new(Vec::new()),
                writer: None,
            });
        }
        let writer = Writer::start(conn)?;
        Ok(Self {
            source,
            readers: Mutex::new(Vec::new()),
            writer: Some(writer),
        })
    }

    pub fn in_memory() -> Result<Self, Error> {
        let uri = format!(
            "file:mf-collections-{}?mode=memory&cache=shared",
            NEXT_MEM.fetch_add(1, Ordering::Relaxed)
        );
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut conn = Connection::open_with_flags(&uri, flags).map_err(|source| Error::Open {
            path: PathBuf::from(&uri),
            source,
        })?;
        prepare(&mut conn, false)?;
        let writer = Writer::start(conn)?;
        Ok(Self {
            source: Source::Memory(uri),
            readers: Mutex::new(Vec::new()),
            writer: Some(writer),
        })
    }

    pub fn writable(&self) -> bool {
        self.writer.is_some()
    }

    fn with_reader<T>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, String>,
    ) -> Result<T, String> {
        let conn = {
            let mut pool = self.readers.lock().unwrap_or_else(PoisonError::into_inner);
            pool.pop()
        };
        let conn = match conn {
            Some(c) => c,
            None => self.source.open_readonly()?,
        };
        let out = f(&conn);
        let mut pool = self.readers.lock().unwrap_or_else(PoisonError::into_inner);
        if pool.len() < 8 {
            pool.push(conn);
        }
        out
    }

    pub fn put(&self, namespace: &str, put: Put) -> Result<(Record, u64), String> {
        validate_storage_namespace(namespace)?;
        let writer = self
            .writer
            .as_ref()
            .ok_or("collections database is read-only")?;
        let (reply_tx, reply_rx) = mpsc::channel();
        writer
            .tx
            .send(Op::Put {
                namespace: namespace.to_owned(),
                put,
                reply: reply_tx,
            })
            .map_err(|_| "collections writer stopped".to_owned())?;
        reply_rx
            .recv()
            .map_err(|_| "collections writer stopped".to_owned())?
    }

    pub fn patch(&self, namespace: &str, patch: Patch) -> Result<(Record, u64), String> {
        validate_storage_namespace(namespace)?;
        let writer = self
            .writer
            .as_ref()
            .ok_or("collections database is read-only")?;
        let (reply_tx, reply_rx) = mpsc::channel();
        writer
            .tx
            .send(Op::Patch {
                namespace: namespace.to_owned(),
                patch,
                reply: reply_tx,
            })
            .map_err(|_| "collections writer stopped".to_owned())?;
        reply_rx
            .recv()
            .map_err(|_| "collections writer stopped".to_owned())?
    }

    pub fn delete(&self, namespace: &str, id: &str) -> Result<(bool, u64), String> {
        validate_storage_namespace(namespace)?;
        validate_id(id)?;
        let writer = self
            .writer
            .as_ref()
            .ok_or("collections database is read-only")?;
        let (reply_tx, reply_rx) = mpsc::channel();
        writer
            .tx
            .send(Op::Delete {
                namespace: namespace.to_owned(),
                id: id.to_owned(),
                reply: reply_tx,
            })
            .map_err(|_| "collections writer stopped".to_owned())?;
        reply_rx
            .recv()
            .map_err(|_| "collections writer stopped".to_owned())?
    }

    pub fn get(&self, namespace: &str, id: &str) -> Result<Option<Record>, String> {
        validate_storage_namespace(namespace)?;
        validate_id(id)?;
        self.with_reader(|conn| {
            conn.query_row(
                "SELECT namespace, id, kind, parent, title, status, tags, data, updated_at
                 FROM records WHERE namespace = ?1 AND id = ?2",
                params![namespace, id],
                row_to_record,
            )
            .optional()
            .map_err(|e| format!("read record: {e}"))
        })
    }

    pub fn revision(&self, namespace: &str) -> Result<u64, String> {
        validate_storage_namespace(namespace)?;
        self.with_reader(|conn| {
            let rev: Option<i64> = conn
                .query_row(
                    "SELECT revision FROM namespaces WHERE namespace = ?1",
                    params![namespace],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| format!("read revision: {e}"))?;
            Ok(rev.and_then(|v| u64::try_from(v).ok()).unwrap_or(0))
        })
    }

    pub fn list(&self, namespace: &str, query: &Query) -> Result<ListPage, String> {
        validate_storage_namespace(namespace)?;
        let kinds = query.effective_kinds();
        for kind in &kinds {
            validate_kind(kind)?;
        }
        let needle = query
            .query
            .as_deref()
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_lowercase);
        let limit = query.effective_limit();
        self.with_reader(|conn| {
            let tx = conn
                .unchecked_transaction()
                .map_err(|e| format!("begin read: {e}"))?;
            let rev: Option<i64> = tx
                .query_row(
                    "SELECT revision FROM namespaces WHERE namespace = ?1",
                    params![namespace],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| format!("read revision: {e}"))?;
            let revision = rev.and_then(|v| u64::try_from(v).ok()).unwrap_or(0);

            let mut sql = String::from(
                "SELECT namespace, id, kind, parent, title, status, tags, data, updated_at \
                 FROM records WHERE namespace = ?",
            );
            let mut bound: Vec<rusqlite::types::Value> =
                vec![rusqlite::types::Value::Text(namespace.to_owned())];
            if !kinds.is_empty() {
                sql.push_str(" AND kind IN (");
                for (i, kind) in kinds.iter().enumerate() {
                    if i > 0 {
                        sql.push(',');
                    }
                    sql.push('?');
                    bound.push(rusqlite::types::Value::Text(kind.clone()));
                }
                sql.push(')');
            }
            if let Some(parent) = &query.parent {
                sql.push_str(" AND parent = ?");
                bound.push(rusqlite::types::Value::Text(parent.clone()));
            }
            if let Some(status) = &query.status {
                sql.push_str(" AND status = ?");
                bound.push(rusqlite::types::Value::Text(status.clone()));
            }
            sql.push_str(" ORDER BY updated_at DESC, id ASC");
            if needle.is_none() {
                sql.push_str(" LIMIT ?");
                bound.push(rusqlite::types::Value::Integer(
                    i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX),
                ));
            }
            let mut stmt = tx
                .prepare_cached(&sql)
                .map_err(|e| format!("prepare list: {e}"))?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(bound), row_to_record)
                .map_err(|e| format!("query list: {e}"))?;
            let mut out = Vec::with_capacity(limit.min(MAX_PUBLISH_ITEMS));
            let mut has_more = false;
            for row in rows {
                let record = row.map_err(|e| format!("read row: {e}"))?;
                if let Some(needle) = &needle
                    && !matches_query(&record, needle)
                {
                    continue;
                }
                if out.len() >= limit {
                    has_more = true;
                    break;
                }
                out.push(record);
            }
            drop(stmt);
            let _ = tx.commit();
            Ok(ListPage {
                records: out,
                revision,
                has_more,
            })
        })
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        if let Some(mut writer) = self.writer.take() {
            writer.shutdown();
        }
    }
}

fn matches_query(record: &Record, needle: &str) -> bool {
    record.title.to_lowercase().contains(needle)
        || record.id.to_lowercase().contains(needle)
        || record.kind.to_lowercase().contains(needle)
        || record
            .status
            .as_deref()
            .is_some_and(|s| s.to_lowercase().contains(needle))
        || record
            .tags
            .iter()
            .any(|t| t.to_lowercase().contains(needle))
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn fresh_id(kind: &str) -> String {
    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed) + 1;
    let ms = now_millis();
    format!("{kind}-{ms:x}-{seq}")
}

fn bump_revision(tx: &rusqlite::Transaction<'_>, namespace: &str, now: i64) -> Result<u64, String> {
    tx.execute(
        "INSERT INTO namespaces (namespace, revision, updated_at) VALUES (?1, 1, ?2)
         ON CONFLICT(namespace) DO UPDATE SET revision = revision + 1, updated_at = excluded.updated_at",
        params![namespace, now],
    )
    .map_err(|e| format!("bump revision: {e}"))?;
    let rev: i64 = tx
        .query_row(
            "SELECT revision FROM namespaces WHERE namespace = ?1",
            params![namespace],
            |row| row.get(0),
        )
        .map_err(|e| format!("read revision: {e}"))?;
    Ok(u64::try_from(rev).unwrap_or(0))
}

fn exec_put(conn: &mut Connection, namespace: &str, put: Put) -> Result<(Record, u64), String> {
    validate_kind(&put.kind)?;
    validate_title(&put.title)?;
    let id = match put.id {
        Some(id) => {
            validate_id(&id)?;
            id
        },
        None => fresh_id(&put.kind),
    };
    if let Some(parent) = &put.parent {
        validate_id(parent)?;
    }
    if let Some(status) = &put.status {
        validate_status(status)?;
    }
    let tags = validate_tags(&put.tags)?;
    let tags_json = serde_json::to_string(&tags).map_err(|e| format!("tags: {e}"))?;
    let data_json = validate_data(&put.data)?;
    let now = now_millis();

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("begin put: {e}"))?;
    let exists: bool = tx
        .query_row(
            "SELECT 1 FROM records WHERE namespace = ?1 AND id = ?2",
            params![namespace, &id],
            |_| Ok(()),
        )
        .optional()
        .map_err(|e| format!("check existing: {e}"))?
        .is_some();
    if !exists {
        let count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM records WHERE namespace = ?1",
                params![namespace],
                |row| row.get(0),
            )
            .map_err(|e| format!("count records: {e}"))?;
        if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_RECORDS_PER_NAMESPACE {
            return Err(format!(
                "namespace `{namespace}` reached the {MAX_RECORDS_PER_NAMESPACE}-record limit"
            ));
        }
    }
    tx.execute(
        "INSERT INTO records (namespace, id, kind, parent, title, status, tags, data, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(namespace, id) DO UPDATE SET
            kind = excluded.kind,
            parent = excluded.parent,
            title = excluded.title,
            status = excluded.status,
            tags = excluded.tags,
            data = excluded.data,
            updated_at = excluded.updated_at",
        params![
            namespace,
            &id,
            &put.kind,
            &put.parent,
            &put.title,
            &put.status,
            &tags_json,
            &data_json,
            now
        ],
    )
    .map_err(|e| format!("write record: {e}"))?;
    let revision = bump_revision(&tx, namespace, now)?;
    tx.commit().map_err(|e| format!("commit put: {e}"))?;

    Ok((
        Record {
            namespace: namespace.to_owned(),
            id,
            kind: put.kind,
            parent: put.parent,
            title: put.title,
            status: put.status,
            tags,
            data: put.data,
            updated_at: now,
        },
        revision,
    ))
}

fn exec_patch(
    conn: &mut Connection,
    namespace: &str,
    patch: Patch,
) -> Result<(Record, u64), String> {
    validate_id(&patch.id)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("begin patch: {e}"))?;
    let mut record = tx
        .query_row(
            "SELECT namespace, id, kind, parent, title, status, tags, data, updated_at
             FROM records WHERE namespace = ?1 AND id = ?2",
            params![namespace, &patch.id],
            row_to_record,
        )
        .optional()
        .map_err(|e| format!("load record: {e}"))?
        .ok_or_else(|| format!("record `{}` not found", patch.id))?;

    if let Some(parent) = patch.parent {
        if let Some(ref id) = parent {
            validate_id(id)?;
        }
        record.parent = parent;
    }
    if let Some(title) = patch.title {
        validate_title(&title)?;
        record.title = title;
    }
    if let Some(status) = patch.status {
        if let Some(ref s) = status {
            validate_status(s)?;
        }
        record.status = status;
    }
    if let Some(tags) = patch.tags {
        record.tags = validate_tags(&tags)?;
    }
    if let Some(data_patch) = patch.data {
        let Some(patch_obj) = data_patch.as_object() else {
            return Err("data patch must be a JSON object".into());
        };
        let mut merged = record.data.as_object().cloned().unwrap_or_else(Map::new);
        for (key, value) in patch_obj {
            if value.is_null() {
                merged.remove(key);
            } else {
                merged.insert(key.clone(), value.clone());
            }
        }
        record.data = Value::Object(merged);
    }

    let tags_json = serde_json::to_string(&record.tags).map_err(|e| format!("tags: {e}"))?;
    let data_json = validate_data(&record.data)?;
    let now = now_millis();
    record.updated_at = now;

    tx.execute(
        "UPDATE records
         SET parent = ?3, title = ?4, status = ?5, tags = ?6, data = ?7, updated_at = ?8
         WHERE namespace = ?1 AND id = ?2",
        params![
            namespace,
            &record.id,
            &record.parent,
            &record.title,
            &record.status,
            &tags_json,
            &data_json,
            now
        ],
    )
    .map_err(|e| format!("update record: {e}"))?;
    let revision = bump_revision(&tx, namespace, now)?;
    tx.commit().map_err(|e| format!("commit patch: {e}"))?;
    Ok((record, revision))
}

fn exec_delete(conn: &mut Connection, namespace: &str, id: &str) -> Result<(bool, u64), String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("begin delete: {e}"))?;
    let changed = tx
        .execute(
            "DELETE FROM records WHERE namespace = ?1 AND id = ?2",
            params![namespace, id],
        )
        .map_err(|e| format!("delete record: {e}"))?;
    let revision = if changed > 0 {
        bump_revision(&tx, namespace, now_millis())?
    } else {
        tx.query_row(
            "SELECT revision FROM namespaces WHERE namespace = ?1",
            params![namespace],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|e| format!("read revision: {e}"))?
        .and_then(|v| u64::try_from(v).ok())
        .unwrap_or(0)
    };
    tx.commit().map_err(|e| format!("commit delete: {e}"))?;
    Ok((changed > 0, revision))
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<Record> {
    let id: String = row.get(1)?;
    let tags_str: String = row.get(6)?;
    let data_str: String = row.get(7)?;
    let tags = serde_json::from_str(&tags_str).unwrap_or_else(|error| {
        tracing::warn!("collections: corrupt tags JSON for record `{id}`: {error}");
        Vec::new()
    });
    let data = serde_json::from_str(&data_str).unwrap_or_else(|error| {
        tracing::warn!("collections: corrupt data JSON for record `{id}`: {error}");
        Value::Object(Map::new())
    });
    Ok(Record {
        namespace: row.get(0)?,
        id,
        kind: row.get(2)?,
        parent: row.get(3)?,
        title: row.get(4)?,
        status: row.get(5)?,
        tags,
        data,
        updated_at: row.get(8)?,
    })
}

fn is_busy(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
}

fn read_user_version(conn: &Connection) -> rusqlite::Result<usize> {
    let deadline = Instant::now() + WAL_OPEN_TIMEOUT;
    loop {
        match conn.pragma_query_value::<i64, _>(None, "user_version", |row| row.get(0)) {
            Ok(v) => return Ok(usize::try_from(v).unwrap_or(0)),
            Err(e) if is_busy(&e) && Instant::now() < deadline => thread::sleep(WAL_RETRY_DELAY),
            Err(e) => return Err(e),
        }
    }
}

fn enable_wal(conn: &Connection) -> rusqlite::Result<()> {
    let deadline = Instant::now() + WAL_OPEN_TIMEOUT;
    loop {
        match conn.pragma_query_value::<String, _>(None, "journal_mode", |row| row.get(0)) {
            Ok(mode) if mode.eq_ignore_ascii_case("wal") => return Ok(()),
            Ok(_) => {},
            Err(e) if is_busy(&e) && Instant::now() < deadline => {
                thread::sleep(WAL_RETRY_DELAY);
                continue;
            },
            Err(e) => return Err(e),
        }
        match conn.pragma_update(None, "journal_mode", "WAL") {
            Ok(()) => return Ok(()),
            Err(e) if is_busy(&e) && Instant::now() < deadline => thread::sleep(WAL_RETRY_DELAY),
            Err(e) => return Err(e),
        }
    }
}

fn prepare(conn: &mut Connection, use_wal: bool) -> Result<bool, Error> {
    let migration = |step: usize| move |source| Error::Migration { step, source };
    conn.busy_timeout(BUSY_TIMEOUT).map_err(migration(0))?;
    let version = read_user_version(conn).map_err(migration(0))?;
    if version > MIGRATIONS.len() {
        return Ok(true);
    }
    if use_wal {
        enable_wal(conn).map_err(migration(0))?;
    }
    conn.pragma_update(None, "synchronous", "NORMAL")
        .map_err(migration(0))?;
    if version < MIGRATIONS.len() {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(migration(1))?;
        let current: i64 = tx
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(migration(0))?;
        let current = usize::try_from(current).unwrap_or(0);
        if current > MIGRATIONS.len() {
            return Ok(true);
        }
        for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
            let step = index + 1;
            tx.execute_batch(sql).map_err(migration(step))?;
            tx.pragma_update(
                None,
                "user_version",
                i64::try_from(step).unwrap_or(i64::MAX),
            )
            .map_err(migration(step))?;
        }
        tx.commit().map_err(migration(MIGRATIONS.len()))?;
    }
    Ok(false)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {super::*, serde_json::json, std::sync::Arc};

    #[test]
    fn crud_tree_queries_and_patch_merge_work() {
        let store = Store::in_memory().unwrap();
        let (film, rev1) = store
            .put("studio", Put {
                kind: "film".into(),
                id: Some("jd-film".into()),
                parent: None,
                title: "JD · Film".into(),
                status: Some("active".into()),
                tags: vec!["feature".into(), "feature".into()],
                data: json!({ "fps": 24, "version": "v1" }),
            })
            .unwrap();
        assert_eq!(rev1, 1);
        assert_eq!(film.tags, vec!["feature"]);

        let (beat, rev2) = store
            .put("studio", Put {
                kind: "beat".into(),
                id: Some("b02".into()),
                parent: Some("jd-film".into()),
                title: "B02 - The embrace".into(),
                status: Some("open".into()),
                tags: vec![],
                data: json!({ "from": 44.25, "to": 52.0 }),
            })
            .unwrap();
        assert_eq!(rev2, 2);
        assert_eq!(beat.parent.as_deref(), Some("jd-film"));

        // Patch merges data keys and removes null keys.
        let (patched, rev3) = store
            .patch("studio", Patch {
                id: "b02".into(),
                status: Some(Some("approved".into())),
                data: Some(json!({ "to": Value::Null, "note": "Hold 6 frames" })),
                ..Patch::default()
            })
            .unwrap();
        assert_eq!(rev3, 3);
        assert_eq!(patched.status.as_deref(), Some("approved"));
        assert_eq!(
            patched.data,
            json!({ "from": 44.25, "note": "Hold 6 frames" })
        );

        // Filtered queries by parent, kind, and search text.
        let children = store
            .list("studio", &Query {
                parent: Some("jd-film".into()),
                ..Query::default()
            })
            .unwrap();
        assert_eq!(children.records.len(), 1);
        assert!(!children.has_more);
        assert_eq!(children.records[0].id, "b02");

        // Namespace isolation: another namespace sees nothing.
        let other = store.list("other", &Query::default()).unwrap();
        assert!(other.records.is_empty());
        assert!(!other.has_more);

        let (deleted, rev4) = store.delete("studio", "b02").unwrap();
        assert!(deleted && rev4 == 4);
        assert!(store.get("studio", "b02").unwrap().is_none());
    }

    #[test]
    fn enforces_data_cap_and_newer_database_readonly() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("collections.sqlite");
        {
            let store = Store::open(&db).unwrap();
            assert!(store.writable());
            let too_big = json!({ "blob": "x".repeat(crate::model::MAX_DATA_BYTES + 1) });
            assert!(
                store
                    .put("studio", Put {
                        kind: "artifact".into(),
                        id: None,
                        parent: None,
                        title: "Big".into(),
                        status: None,
                        tags: vec![],
                        data: too_big,
                    })
                    .is_err()
            );
        }
        // Simulate a newer app bumping user_version.
        let conn = Connection::open(&db).unwrap();
        conn.pragma_update(None, "user_version", 99i64).unwrap();
        drop(conn);

        let ro = Store::open(&db).unwrap();
        assert!(!ro.writable());
        assert!(ro.list("studio", &Query::default()).is_ok());
        assert!(
            ro.put("studio", Put {
                kind: "film".into(),
                id: None,
                parent: None,
                title: "Blocked".into(),
                status: None,
                tags: vec![],
                data: json!({}),
            })
            .is_err()
        );
    }

    #[test]
    fn concurrent_readers_and_writers_never_fail() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("collections.sqlite")).unwrap());
        let mut handles = Vec::new();
        for w in 0..4 {
            let s = Arc::clone(&store);
            handles.push(thread::spawn(move || {
                for i in 0..25 {
                    s.put("studio", Put {
                        kind: "beat".into(),
                        id: Some(format!("w{w}-{i}")),
                        parent: None,
                        title: format!("Beat {w}-{i}"),
                        status: None,
                        tags: vec![],
                        data: json!({ "i": i }),
                    })
                    .unwrap();
                }
            }));
        }
        for _ in 0..4 {
            let s = Arc::clone(&store);
            handles.push(thread::spawn(move || {
                for _ in 0..40 {
                    let _ = s.list("studio", &Query::default()).unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let all = store.list("studio", &Query::default()).unwrap();
        assert_eq!(all.records.len(), 100);
        assert_eq!(all.revision, 100);
        assert!(!all.has_more);

        let paged = store
            .list("studio", &Query {
                limit: Some(10),
                ..Query::default()
            })
            .unwrap();
        assert_eq!(paged.records.len(), 10);
        assert!(paged.has_more);
    }
}
