//! The memories, in one SQLite file for all of the user's apps.

use {
    crate::words,
    moonkit_memory::Query,
    rusqlite::{
        Connection, OptionalExtension as _, Result, Row, Transaction, TransactionBehavior, params,
    },
    std::{cell::Cell, path::Path, time::Duration},
};

/// Memories kept at once, over all apps.
const MOST: i64 = 5000;
/// How much may be pinned, in bytes: every new chat reads all of it.
pub(crate) const PINNED: i64 = 4000;
/// How many an app's agents may have waiting for the user to keep.
const WAITING: i64 = 50;
/// Seconds a forgotten one can be brought back.
const KEPT: i64 = 30 * 24 * 3600;

/// The schema, a step for each version: only ever add one.
const MIGRATIONS: &[&str] = &[
    "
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
",
    "
ALTER TABLE memories ADD COLUMN waiting INTEGER NOT NULL DEFAULT 0;
ALTER TABLE memories ADD COLUMN replaces INTEGER;
",
];

/// The last two are of the one it corrects, while that is still to go.
const FIELDS: &str = "id, text, app, pinned, writer, source, updated, waiting, replaces,
    (SELECT old.text FROM memories old WHERE old.id = memories.replaces AND memories.waiting
        AND old.forgotten IS NULL AND NOT old.pinned
        AND (old.app IS NULL OR old.app = memories.app)),
    (SELECT old.app IS NULL FROM memories old WHERE old.id = memories.replaces)";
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
    /// An agent wrote it, and the user has not kept it yet: only they, and
    /// the chat it is from, hear of it.
    pub(crate) waiting: bool,
    /// The one this corrects, which goes once the user keeps this.
    pub(crate) replaces: Option<i64>,
    /// What that one says, and whether it is for every app, as this will be:
    /// the user agrees to both as they keep this.
    pub(crate) corrects: Option<(String, bool)>,
}

/// What to keep anew; an agent's waits for the user.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct New<'a> {
    pub(crate) text: &'a str,
    pub(crate) every: bool,
    pub(crate) pinned: bool,
    pub(crate) writer: Option<&'a str>,
    pub(crate) source: Option<&'a str>,
    pub(crate) replaces: Option<i64>,
}

/// What the user changes of one; what is `None` stays. Any change, even of
/// nothing, keeps one that waits.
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
    /// SQLite's count of what other connections wrote, as last read.
    version: Cell<i64>,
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
            version: Cell::new(0),
        };
        store.moved()?;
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
    /// those that wait, then the others, newest first.
    pub(crate) fn list(&self, most: usize) -> Told<Vec<Memory>> {
        self.all(
            &format!(
                "SELECT {FIELDS} FROM memories WHERE {HERE}
                 ORDER BY pinned DESC, waiting DESC, CASE pinned WHEN 1 THEN id ELSE -updated END, id DESC
                 LIMIT ?2"
            ),
            params![self.app, limit(most)],
        )
    }

    /// Those of `ids` the app has.
    pub(crate) fn some(&self, ids: &[i64]) -> Told<Vec<Memory>> {
        let mut query = self
            .db
            .prepare_cached(&format!(
                "SELECT {FIELDS} FROM memories WHERE {HERE} AND id = ?2"
            ))
            .map_err(told)?;
        let mut found = Vec::new();
        for id in ids {
            let memory = query
                .query_row(params![self.app, id], read)
                .optional()
                .map_err(told)?;
            found.extend(memory);
        }
        Ok(found)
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
    /// best first. A word may be the start of one. Those that wait are only
    /// found with `waiting`.
    pub(crate) fn search(&self, text: &str, most: usize, waiting: bool) -> Told<Vec<Memory>> {
        // `Query` keeps `dark_mode` one phrase. Memories are prose, so its words
        // may be apart in one.
        let Some(query) = Query::new(&text.replace('_', " ")) else {
            return Ok(Vec::new());
        };
        let select = format!(
            "SELECT {FIELDS} FROM memories
             JOIN (SELECT rowid AS word, rank FROM memory_words WHERE memory_words MATCH ?3)
               ON word = id
             WHERE {HERE} AND (?4 OR NOT waiting) ORDER BY rank, id DESC LIMIT ?2"
        );
        for expression in query.tries() {
            let found = self.all(&select, params![self.app, limit(most), expression, waiting])?;
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }

    /// Whether another app changed the file since this was last asked.
    pub(crate) fn moved(&self) -> Told<bool> {
        let version: i64 = self
            .db
            .pragma_query_value(None, "data_version", |row| row.get(0))
            .map_err(told)?;
        Ok(self.version.replace(version) != version)
    }

    /// Runs `act` with the file to itself: what it reads is so until what it
    /// writes is kept, all of it, or none if it fails.
    pub(crate) fn write<T>(&self, act: impl FnOnce(&Writer) -> Told<T>) -> Told<T> {
        let tx =
            Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate).map_err(told)?;
        let done = act(&Writer(self))?;
        tx.commit().map_err(told)?;
        Ok(done)
    }

    fn waiting(&self) -> Told<i64> {
        self.db
            .query_row(
                &format!("SELECT count(*) FROM memories WHERE {HERE} AND waiting"),
                [&self.app],
                |row| row.get(0),
            )
            .map_err(told)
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

/// The store while no other app writes to it ([`Store::write`]).
pub(crate) struct Writer<'a>(&'a Store);

impl std::ops::Deref for Writer<'_> {
    type Target = Store;

    fn deref(&self) -> &Store {
        self.0
    }
}

impl Writer<'_> {
    /// Keeps `new`; its id, and whether it is new. The same words again are
    /// the memory that is there; but a correction that says what another
    /// memory does still has one to replace, so it waits as any.
    pub(crate) fn add(&self, new: New, now: i64) -> Told<(i64, bool)> {
        let text = words::clean(new.text)?;
        let known = self
            .db
            .query_row(
                &format!(
                    "SELECT id FROM memories WHERE {HERE} AND CASE WHEN ?3 IS NULL
                         THEN text = ?2 COLLATE NOCASE
                         ELSE text = ?2 AND (id = ?3 OR (waiting AND replaces = ?3)) END
                     ORDER BY waiting, id LIMIT 1"
                ),
                params![self.app, text, new.replaces],
                |row| row.get(0),
            )
            .optional()
            .map_err(told)?;
        if let Some(id) = known {
            if new.writer.is_none() {
                self.change(id, Change::default(), now)?;
            }
            return Ok((id, false));
        }
        self.room()?;
        let waiting = new.writer.is_some();
        if waiting {
            self.may_wait()?;
        }
        if new.pinned {
            self.fits(&text, 0)?;
        }
        let app = (!new.every).then_some(&self.app);
        self.db
            .execute(
                "INSERT INTO memories (text, app, pinned, writer, source, created, updated, waiting, replaces)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8)",
                params![
                    text, app, new.pinned, new.writer, new.source, now, waiting, new.replaces
                ],
            )
            .map_err(told)?;
        Ok((self.db.last_insert_rowid(), true))
    }

    pub(crate) fn change(&self, id: i64, change: Change, now: i64) -> Told<()> {
        let was = self.get(id)?;
        let text = change
            .text
            .map_or_else(|| Ok(was.text.clone()), words::clean)?;
        let pinned = change.pinned.unwrap_or(was.pinned);
        if pinned && (!was.pinned || text.len() > was.text.len()) {
            self.fits(&text, id)?;
        }
        // One the user pinned since is not an agent's to replace.
        let replaced = was
            .replaces
            .filter(|_| was.waiting)
            .and_then(|old| self.get(old).ok())
            .filter(|old| !old.pinned);
        // Kept, it takes the place of one that says the same.
        let twin = if was.waiting {
            self.twin(&was, &text)?
        } else {
            None
        };
        let app = match (change.every, &replaced) {
            (Some(true), _) => None,
            (Some(false), _) => Some(self.app.clone()),
            (None, Some(old)) => old.app.clone(),
            (None, None) => was.app,
        };
        // What the user pinned for one app is not told to every app for it.
        let twin = twin.filter(|twin| !twin.pinned || twin.app.is_none() || app.is_some());
        let (app, pinned) = twin.as_ref().map_or((app.clone(), pinned), |twin| {
            (app.clone().and(twin.app.clone()), pinned || twin.pinned)
        });
        // Pinning it is no news about it: it keeps its place in the list.
        let same = text == was.text;
        let updated = if same {
            was.updated
        } else {
            now
        };
        // New words are whose they are now.
        let writer = if same {
            was.writer.as_deref()
        } else {
            None
        };
        self.db
            .execute(
                "UPDATE memories SET text = ?2, app = ?3, pinned = ?4, updated = ?5, writer = ?6,
                 waiting = 0, replaces = NULL WHERE id = ?1",
                params![id, text, app, pinned, updated, writer],
            )
            .map_err(told)?;
        for old in replaced.iter().chain(&twin) {
            self.forget(old.id, now)?;
        }
        Ok(())
    }

    /// The memory that says `text`, but for `memory`, what it corrects, and
    /// one that waits to correct another.
    fn twin(&self, memory: &Memory, text: &str) -> Told<Option<Memory>> {
        self.db
            .query_row(
                &format!(
                    "SELECT {FIELDS} FROM memories
                     WHERE {HERE} AND id NOT IN (?2, ?4) AND text = ?3 COLLATE NOCASE
                       AND NOT (waiting AND replaces IS NOT NULL)
                     ORDER BY waiting, id LIMIT 1"
                ),
                params![self.app, memory.id, text, memory.replaces.unwrap_or(0)],
                read,
            )
            .optional()
            .map_err(told)
    }

    /// Forgets one, for now: [`Writer::restore`] brings it back.
    pub(crate) fn forget(&self, id: i64, now: i64) -> Told<()> {
        self.get(id)?;
        self.db
            .execute("UPDATE memories SET forgotten = ?2 WHERE id = ?1", [
                id, now,
            ])
            .map(drop)
            .map_err(told)
    }

    /// Brings back one the app forgot, if there is still room for it.
    pub(crate) fn restore(&self, id: i64) -> Told<()> {
        let was = self
            .db
            .query_row(
                &format!(
                    "SELECT {FIELDS} FROM memories
                     WHERE id = ?1 AND (app IS NULL OR app = ?2) AND forgotten IS NOT NULL"
                ),
                params![id, self.app],
                read,
            )
            .optional()
            .map_err(told)?;
        let Some(was) = was else {
            // Another window may have brought it back already.
            return self
                .get(id)
                .map(drop)
                .map_err(|_| "It was forgotten for good".to_owned());
        };
        self.room()?;
        if was.waiting {
            self.may_wait()?;
        }
        if was.pinned {
            self.fits(&was.text, id)?;
        }
        self.db
            .execute("UPDATE memories SET forgotten = NULL WHERE id = ?1", [id])
            .map(drop)
            .map_err(told)
    }

    /// An error if no more are kept.
    fn room(&self) -> Told<()> {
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
        Ok(())
    }

    /// An error if the user has enough to look at.
    fn may_wait(&self) -> Told<()> {
        if self.waiting()? >= WAITING {
            return Err(format!(
                "{WAITING} wait for the user to keep them, the most there can be"
            ));
        }
        Ok(())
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
        waiting: row.get(7)?,
        replaces: row.get(8)?,
        corrects: row
            .get::<_, Option<String>>(9)?
            .zip(row.get::<_, Option<bool>>(10)?),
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
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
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
