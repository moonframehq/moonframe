//! The memories, in one SQLite file for all of the user's apps.

use {
    crate::words,
    rusqlite::{Connection, OptionalExtension as _, Result, Row, params},
    std::{path::Path, time::Duration},
};

/// Memories kept at once, over all apps.
const MOST: i64 = 5000;
/// How much may be pinned, in bytes: every new chat reads all of it.
pub(crate) const PINNED: i64 = 4000;
/// Seconds a forgotten one can be brought back.
const KEPT: i64 = 30 * 24 * 3600;

/// The schema, a step for each version: only ever add one.
const MIGRATIONS: &[&str] = &["
CREATE TABLE memories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    text TEXT NOT NULL,
    app TEXT,
    pinned INTEGER NOT NULL DEFAULT 0,
    writer TEXT,
    source TEXT,
    created INTEGER NOT NULL,
    updated INTEGER NOT NULL,
    forgotten INTEGER
);
CREATE INDEX newest ON memories (updated DESC, id DESC) WHERE forgotten IS NULL;
CREATE VIRTUAL TABLE memory_words USING fts5(
    text, content = 'memories', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3'
);
CREATE TRIGGER memory_added AFTER INSERT ON memories BEGIN
    INSERT INTO memory_words (rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER memory_removed AFTER DELETE ON memories BEGIN
    INSERT INTO memory_words (memory_words, rowid, text) VALUES ('delete', old.id, old.text);
END;
CREATE TRIGGER memory_changed AFTER UPDATE OF text ON memories BEGIN
    INSERT INTO memory_words (memory_words, rowid, text) VALUES ('delete', old.id, old.text);
    INSERT INTO memory_words (rowid, text) VALUES (new.id, new.text);
END;
"];

const FIELDS: &str = "id, text, app, pinned, writer, source, updated";
/// Those the app `?1` has: its own, and those for every app.
const HERE: &str = "forgotten IS NULL AND (app IS NULL OR app = ?1)";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Memory {
    pub(crate) id: i64,
    pub(crate) text: String,
    /// The app it is for; none is every app.
    pub(crate) app: Option<String>,
    pub(crate) pinned: bool,
    /// The agent that saved it; none is the user.
    pub(crate) writer: Option<String>,
    /// The window of the chat it was saved in.
    pub(crate) source: Option<String>,
    pub(crate) updated: i64,
}

/// What to keep anew.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct New<'a> {
    pub(crate) text: &'a str,
    pub(crate) every: bool,
    pub(crate) pinned: bool,
    pub(crate) writer: Option<&'a str>,
    pub(crate) source: Option<&'a str>,
}

/// What to change of one; what is `None` stays.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Change<'a> {
    pub(crate) text: Option<&'a str>,
    pub(crate) every: Option<bool>,
    pub(crate) pinned: Option<bool>,
}

/// The memories one app sees.
pub(crate) struct Store {
    db: Connection,
    app: String,
}

type Told<T> = std::result::Result<T, String>;

impl Store {
    pub(crate) fn open(path: &Path, app: &str) -> Told<Self> {
        let failed = |error: String| format!("cannot open the memories: {error}");
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|error| failed(error.to_string()))?;
        }
        private(path).map_err(|error| failed(error.to_string()))?;
        let db = Connection::open(path)
            .and_then(ready)
            .map_err(|error| failed(error.to_string()))?;
        let store = Self {
            db,
            app: app.to_owned(),
        };
        Ok(store)
    }

    /// Drops for good what was forgotten long before `now`.
    pub(crate) fn sweep(&self, now: i64) -> Told<()> {
        self.db
            .execute("DELETE FROM memories WHERE forgotten < ?1", [now - KEPT])
            .map(drop)
            .map_err(told)
    }

    /// Up to `most` of the app's: the pinned in the order they were made,
    /// then the others, newest first.
    pub(crate) fn list(&self, most: usize) -> Told<Vec<Memory>> {
        self.all(
            &format!(
                "SELECT {FIELDS} FROM memories WHERE {HERE}
                 ORDER BY pinned DESC, CASE pinned WHEN 1 THEN id ELSE -updated END, id DESC
                 LIMIT ?2"
            ),
            params![self.app, limit(most)],
        )
    }

    /// How many the app has.
    pub(crate) fn count(&self) -> Told<i64> {
        self.db
            .query_row(
                &format!("SELECT count(*) FROM memories WHERE {HERE}"),
                [&self.app],
                |row| row.get(0),
            )
            .map_err(told)
    }

    pub(crate) fn get(&self, id: i64) -> Told<Memory> {
        self.db
            .query_row(
                &format!("SELECT {FIELDS} FROM memories WHERE {HERE} AND id = ?2"),
                params![self.app, id],
                read,
            )
            .optional()
            .map_err(told)?
            .ok_or_else(|| format!("There is no memory {id}"))
    }

    /// Up to `most` that hold every word of `text`, else any of them, the
    /// best first. A word may be the start of one.
    pub(crate) fn search(&self, text: &str, most: usize) -> Told<Vec<Memory>> {
        for any in [false, true] {
            let Some(query) = words::query(text, any) else {
                break;
            };
            let found = self.all(
                &format!(
                    "SELECT {FIELDS} FROM memories
                     JOIN (SELECT rowid AS word, rank FROM memory_words WHERE memory_words MATCH ?3)
                       ON word = id
                     WHERE {HERE} ORDER BY rank, id DESC LIMIT ?2"
                ),
                params![self.app, limit(most), query],
            )?;
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }

    /// Keeps `new`; its id, and whether it is new. The same words again are
    /// the memory that is there.
    pub(crate) fn add(&mut self, new: New, now: i64) -> Told<(i64, bool)> {
        let text = words::clean(new.text)?;
        let known = self
            .db
            .query_row(
                &format!("SELECT id FROM memories WHERE {HERE} AND text = ?2 COLLATE NOCASE"),
                params![self.app, text],
                |row| row.get(0),
            )
            .optional()
            .map_err(told)?;
        if let Some(id) = known {
            return Ok((id, false));
        }
        let kept: i64 = self
            .db
            .query_row(
                "SELECT count(*) FROM memories WHERE forgotten IS NULL",
                [],
                |row| row.get(0),
            )
            .map_err(told)?;
        if kept >= MOST {
            return Err(format!(
                "{MOST} memories are kept, the most there can be: forget some first"
            ));
        }
        if new.pinned {
            self.fits(&text, 0)?;
        }
        let app = (!new.every).then_some(&self.app);
        self.db
            .execute(
                "INSERT INTO memories (text, app, pinned, writer, source, created, updated)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![text, app, new.pinned, new.writer, new.source, now],
            )
            .map_err(told)?;
        Ok((self.db.last_insert_rowid(), true))
    }

    pub(crate) fn change(&mut self, id: i64, change: Change, now: i64) -> Told<()> {
        let was = self.get(id)?;
        let text = change
            .text
            .map_or_else(|| Ok(was.text.clone()), words::clean)?;
        let pinned = change.pinned.unwrap_or(was.pinned);
        if pinned && (!was.pinned || text.len() > was.text.len()) {
            self.fits(&text, id)?;
        }
        let app = match change.every {
            Some(true) => None,
            Some(false) => Some(self.app.clone()),
            None => was.app,
        };
        // Pinning it is no news about it: it keeps its place in the list.
        let updated = if text == was.text {
            was.updated
        } else {
            now
        };
        self.db
            .execute(
                "UPDATE memories SET text = ?2, app = ?3, pinned = ?4, updated = ?5 WHERE id = ?1",
                params![id, text, app, pinned, updated],
            )
            .map(drop)
            .map_err(told)
    }

    /// Forgets one, for now: [`Store::restore`] brings it back.
    pub(crate) fn forget(&mut self, id: i64, now: i64) -> Told<()> {
        self.get(id)?;
        self.db
            .execute("UPDATE memories SET forgotten = ?2 WHERE id = ?1", [
                id, now,
            ])
            .map(drop)
            .map_err(told)
    }

    /// Brings back one the app forgot.
    pub(crate) fn restore(&mut self, id: i64) -> Told<()> {
        let back = self
            .db
            .execute(
                "UPDATE memories SET forgotten = NULL
                 WHERE id = ?1 AND (app IS NULL OR app = ?2)",
                params![id, self.app],
            )
            .map_err(told)?;
        if back == 0 {
            return Err("It was forgotten for good".to_owned());
        }
        Ok(())
    }

    /// An error unless `text` may be pinned beside what is, but for `id`.
    fn fits(&self, text: &str, id: i64) -> Told<()> {
        let taken: i64 = self
            .db
            .query_row(
                &format!(
                    "SELECT coalesce(sum(length(CAST(text AS BLOB))), 0) FROM memories
                     WHERE {HERE} AND pinned AND id != ?2"
                ),
                params![self.app, id],
                |row| row.get(0),
            )
            .map_err(told)?;
        if taken + limit(text.len()) > PINNED {
            return Err("Every chat reads what is pinned, and that is full: unpin one".to_owned());
        }
        Ok(())
    }

    fn all(&self, sql: &str, params: impl rusqlite::Params) -> Told<Vec<Memory>> {
        self.db
            .prepare_cached(sql)
            .and_then(|mut query| query.query_map(params, read)?.collect())
            .map_err(told)
    }
}

fn read(row: &Row) -> Result<Memory> {
    Ok(Memory {
        id: row.get(0)?,
        text: row.get(1)?,
        app: row.get(2)?,
        pinned: row.get(3)?,
        writer: row.get(4)?,
        source: row.get(5)?,
        updated: row.get(6)?,
    })
}

fn limit(most: usize) -> i64 {
    i64::try_from(most).unwrap_or(i64::MAX)
}

fn told(error: rusqlite::Error) -> String {
    format!("the memories could not be read or written: {error}")
}

fn ready(mut db: Connection) -> Result<Connection> {
    // Another of the user's apps may be writing.
    db.busy_timeout(Duration::from_secs(5))?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "NORMAL")?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let version: u32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    for (step, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", step as i64 + 1)?;
    }
    tx.commit()?;
    Ok(db)
}

/// Makes the file before SQLite does, for the user alone. Its `-wal` and
/// `-shm` get the same rights.
fn private(path: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        options.mode(0o600);
        options
            .open(path)?
            .set_permissions(std::fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    options.open(path).map(drop)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
