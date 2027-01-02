//! The chats and what was said in them, in SQLite. `words` is the search's own
//! index: a row per chat, holding its title and all that was said as `words`
//! cuts it, from which no text can be read back whole.

use {
    super::{said::Said, words},
    crate::Chat,
    rusqlite::{Connection, OptionalExtension as _, Params, Row, params},
    std::{fs, path::Path, time::Duration},
};

/// What the user is told went wrong.
#[derive(Debug)]
pub(super) enum Fault {
    // keep-sorted start
    /// Something they can do nothing about, or can.
    Said(String),
    Sqlite(rusqlite::Error),
    // keep-sorted end
}

impl From<rusqlite::Error> for Fault {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<&str> for Fault {
    fn from(why: &str) -> Self {
        Self::Said(why.to_owned())
    }
}

impl From<String> for Fault {
    fn from(why: String) -> Self {
        Self::Said(why)
    }
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Said(why) => f.write_str(why),
            Self::Sqlite(error) => write!(f, "the chats' history: {error}"),
        }
    }
}

pub(super) type Result<T> = std::result::Result<T, Fault>;

/// The schema's version, in `user_version`. A later one is left alone.
const VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE folders (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL
);
CREATE TABLE chats (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    owner TEXT NOT NULL,
    agent TEXT NOT NULL,
    cwd TEXT NOT NULL,
    created INTEGER NOT NULL,
    session TEXT,
    title TEXT NOT NULL DEFAULT '',
    reply TEXT,
    folder INTEGER REFERENCES folders (id) ON DELETE SET NULL,
    favorite INTEGER NOT NULL DEFAULT 0,
    unread INTEGER NOT NULL DEFAULT 0,
    -- It ended as the app was closed, so opening it starts it again.
    asleep INTEGER NOT NULL DEFAULT 0,
    -- When something was last said, by the clock then.
    updated INTEGER NOT NULL,
    -- The same for deleting old ones, but never before another chat's.
    aged INTEGER NOT NULL,
    -- Whether what was said is here: 0 for a chat from before there was a
    -- history, 2 for one whose agent has no record of it either.
    heard INTEGER NOT NULL
);
CREATE INDEX chats_updated ON chats (updated);
CREATE INDEX chats_folder ON chats (folder, updated);
CREATE INDEX chats_favorite ON chats (updated) WHERE favorite = 1;
CREATE INDEX chats_unread ON chats (folder) WHERE unread = 1;
CREATE INDEX chats_aged ON chats (aged);
CREATE TABLE messages (
    chat INTEGER NOT NULL REFERENCES chats (n) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    user INTEGER NOT NULL,
    text TEXT NOT NULL,
    files INTEGER NOT NULL DEFAULT 0,
    guest TEXT,
    PRIMARY KEY (chat, at)
);
CREATE TABLE settings (name TEXT PRIMARY KEY, value INTEGER NOT NULL) WITHOUT ROWID;
CREATE VIRTUAL TABLE words USING fts5(
    text, content = '', contentless_delete = 1, detail = none,
    tokenize = 'ascii', prefix = '1 2 3'
);
";

/// The other computers chats run on. No part of [`VERSION`], as an app from
/// before it reads the rest as well as ever.
const HOSTS: &str = "
CREATE TABLE IF NOT EXISTS hosts (
    chat INTEGER PRIMARY KEY REFERENCES chats (n) ON DELETE CASCADE,
    id TEXT NOT NULL,
    name TEXT NOT NULL
);
";

/// The chats that lack the app's brief (see `channel`), likewise no part of
/// [`VERSION`].
const UNBRIEFED: &str = "
CREATE TABLE IF NOT EXISTS unbriefed (
    chat INTEGER PRIMARY KEY REFERENCES chats (n) ON DELETE CASCADE
);
";

/// The real folder of each chat, from before its agent first ran (see
/// [`Chat::folder`]). As the hosts, no part of [`VERSION`].
const PINNED: &str = "
CREATE TABLE IF NOT EXISTS pinned (
    chat INTEGER PRIMARY KEY REFERENCES chats (n) ON DELETE CASCADE,
    folder TEXT NOT NULL
);
";

/// What the user calls a chat, over the title its agent gave it, which `was`
/// keeps for when they no longer do. As the hosts, no part of [`VERSION`].
const NAMES: &str = "
CREATE TABLE IF NOT EXISTS names (
    chat INTEGER PRIMARY KEY REFERENCES chats (n) ON DELETE CASCADE,
    name TEXT NOT NULL,
    was TEXT NOT NULL
);
";

/// Retain the private ACP thread even when the active set evicts a chat.
/// Older histories can still resume their saved native sessions.
const MOLTIS: &str = "
CREATE TABLE IF NOT EXISTS moltis (
    chat INTEGER PRIMARY KEY REFERENCES chats (n) ON DELETE CASCADE,
    profile TEXT NOT NULL,
    thread TEXT
);
";

/// Which plugin sent a message (`app:poke-chat`). As the hosts, no part of
/// [`VERSION`].
const POKES: &str = "
CREATE TABLE IF NOT EXISTS pokes (
    chat INTEGER NOT NULL,
    at INTEGER NOT NULL,
    by TEXT NOT NULL,
    PRIMARY KEY (chat, at),
    FOREIGN KEY (chat, at) REFERENCES messages (chat, at) ON DELETE CASCADE
);
";

/// What is kept of a chat beside its words.
#[derive(Clone, Debug)]
pub(crate) struct Record {
    pub(super) id: String,
    pub(super) owner: String,
    pub(super) agent: String,
    pub(super) cwd: String,
    /// The chat's own `folder`: `cwd` as it was, with no link left in it.
    pub(super) folder: Option<String>,
    /// The computer it runs on when that is another: its id and name.
    pub(super) host: Option<(String, String)>,
    pub(super) created: u64,
    pub(super) session: Option<String>,
    pub(super) thread_id: Option<herdr_chat_protocol::thread::ThreadId>,
    pub(super) favorite: bool,
    pub(super) asleep: bool,
    /// It is from before the history, which may lack what was said in it.
    pub(super) old: bool,
    pub(super) unbriefed: bool,
}

impl Record {
    pub(super) fn of(chat: &Chat) -> Self {
        Self {
            id: chat.id.clone(),
            owner: chat.owner.clone(),
            agent: chat.agent.clone(),
            cwd: chat.cwd.clone(),
            folder: (chat.folder.as_ref()).and_then(|folder| folder.to_str().map(str::to_owned)),
            host: (chat.host.as_ref()).map(|host| (host.id.clone(), host.name.clone())),
            created: chat.created,
            session: chat.session.clone(),
            thread_id: chat.thread_id,
            favorite: chat.favorite,
            asleep: matches!(&chat.phase, crate::Phase::Ended(why) if why == crate::wake::ASLEEP),
            old: chat.past.old,
            unbriefed: chat.unbriefed,
        }
    }
}

pub(crate) struct Db {
    pub(super) sqlite: Connection,
}

impl Db {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let failed = |error: std::io::Error| format!("{}: {error}", path.display());
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        // Only the user may read it; SQLite gives its other files the same.
        let mut options = fs::OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(path).map_err(failed)?;
        let mut sqlite = Connection::open(path)?;
        sqlite.busy_timeout(Duration::from_secs(2))?;
        sqlite.set_prepared_statement_cache_capacity(64);
        let version: i64 = sqlite.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > VERSION {
            return Err("the chats' history is from a newer version of the app".into());
        }
        sqlite.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
        sqlite.pragma_update(None, "synchronous", "NORMAL")?;
        sqlite.pragma_update(None, "foreign_keys", true)?;
        // What is deleted is gone from the file too.
        sqlite.pragma_update(None, "secure_delete", true)?;
        sqlite.pragma_update(None, "cache_size", -16_384)?;
        if version == 0 {
            let change = sqlite.transaction()?;
            change.execute_batch(SCHEMA)?;
            change.pragma_update(None, "user_version", VERSION)?;
            change.commit()?;
        }
        sqlite.execute_batch(HOSTS)?;
        sqlite.execute_batch(PINNED)?;
        sqlite.execute_batch(UNBRIEFED)?;
        sqlite.execute_batch(NAMES)?;
        sqlite.execute_batch(MOLTIS)?;
        sqlite.execute_batch(POKES)?;
        Ok(Self { sqlite })
    }

    /// Runs `work`, all of it or none.
    pub(super) fn whole<T>(&self, work: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        let change = self.sqlite.unchecked_transaction()?;
        let done = work(self)?;
        change.commit()?;
        Ok(done)
    }

    pub(super) fn run(&self, sql: &str, params: impl Params) -> Result<usize> {
        Ok(self.sqlite.prepare_cached(sql)?.execute(params)?)
    }

    pub(super) fn one<T>(
        &self,
        sql: &str,
        params: impl Params,
        read: impl FnOnce(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Option<T>> {
        let mut query = self.sqlite.prepare_cached(sql)?;
        Ok(query.query_row(params, read).optional()?)
    }

    pub(super) fn all<T>(
        &self,
        sql: &str,
        params: impl Params,
        read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        let mut query = self.sqlite.prepare_cached(sql)?;
        let found = query.query_map(params, read)?;
        Ok(found.collect::<rusqlite::Result<_>>()?)
    }

    /// Keeps `record`, at `now` when it says nothing better; whether it
    /// changed anything.
    pub(super) fn record(&self, record: &Record, now: u64) -> Result<bool> {
        // A loaded favorite is unmarked in memory first, and so here.
        self.releasing(&record.id, now, |db| db.put(record, now))
    }

    /// Keeps `record` only where the chat is not kept yet. Words may be saved
    /// late, and what came with them must not undo what changed since.
    pub(super) fn add(&self, record: &Record, now: u64) -> Result<()> {
        let there = self.one("SELECT 1 FROM chats WHERE id = ?", [&record.id], |_| Ok(()))?;
        if there.is_none() {
            self.put(record, now)?;
        }
        Ok(())
    }

    fn put(&self, record: &Record, now: u64) -> Result<bool> {
        let created = match record.created {
            0 => now,
            created => created,
        };
        let changed = self.run(
            "INSERT INTO chats (id, owner, agent, cwd, created, session, favorite, asleep, updated,
                aged, heard)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?5, ?5, ?9)
             ON CONFLICT (id) DO UPDATE SET agent = ?3, cwd = ?4, session = ?6, favorite = ?7,
                asleep = ?8
             WHERE (agent, cwd, favorite, asleep) IS NOT (?3, ?4, ?7, ?8) OR session IS NOT ?6",
            params![
                record.id,
                record.owner,
                record.agent,
                record.cwd,
                sql(created),
                record.session,
                record.favorite,
                record.asleep,
                i64::from(!record.old),
            ],
        )?;
        if record.agent == "moltis" {
            self.run(
                "INSERT INTO moltis (chat, profile, thread)
                 SELECT n, ?2, ?3 FROM chats WHERE id = ?1
                 ON CONFLICT (chat) DO UPDATE SET thread = ?3
                 WHERE thread IS NOT ?3 AND profile = ?2",
                params![
                    record.id,
                    crate::models::profile(),
                    record.thread_id.map(|id| id.to_string())
                ],
            )?;
        }
        if let Some((id, name)) = &record.host {
            self.run(
                "INSERT INTO hosts (chat, id, name)
                 SELECT n, ?2, ?3 FROM chats WHERE id = ?1
                 ON CONFLICT (chat) DO UPDATE SET id = ?2, name = ?3
                 WHERE (id, name) IS NOT (?2, ?3)",
                params![record.id, id, name],
            )?;
        }
        let brief = if record.unbriefed {
            "INSERT OR IGNORE INTO unbriefed (chat) SELECT n FROM chats WHERE id = ?"
        } else {
            "DELETE FROM unbriefed WHERE chat = (SELECT n FROM chats WHERE id = ?)"
        };
        self.run(brief, [&record.id])?;
        if let Some(folder) = &record.folder {
            self.run(
                "INSERT INTO pinned (chat, folder)
                 SELECT n, ?2 FROM chats WHERE id = ?1
                 ON CONFLICT (chat) DO UPDATE SET folder = ?2 WHERE folder IS NOT ?2",
                params![record.id, folder],
            )?;
        }
        Ok(changed > 0)
    }

    /// The folders the chats work in.
    pub(super) fn cwds(&self) -> Result<Vec<String>> {
        self.all("SELECT DISTINCT cwd FROM chats", [], |row| row.get(0))
    }

    /// Later than the time that begins any chat's id, in milliseconds.
    pub(super) fn ids_from(&self) -> Result<u64> {
        let latest = self.one("SELECT max(CAST(id AS INTEGER)) FROM chats", [], |row| {
            row.get::<_, Option<i64>>(0)
        })?;
        let latest = u64::try_from(latest.flatten().unwrap_or_default()).unwrap_or_default();
        Ok(latest.saturating_add(1))
    }

    /// All that was said in the chat `id`, in order.
    pub(super) fn said(&self, id: &str) -> Result<Vec<Said>> {
        let n = self.one("SELECT n FROM chats WHERE id = ?", [id], |row| row.get(0))?;
        n.map_or_else(|| Ok(Vec::new()), |n| self.messages(n))
    }

    pub(super) fn messages(&self, chat: i64) -> Result<Vec<Said>> {
        self.all(
            "SELECT m.user, m.text, m.files, m.guest, p.by
             FROM messages m
             LEFT JOIN pokes p ON p.chat = m.chat AND p.at = m.at
             WHERE m.chat = ?
             ORDER BY m.at",
            [chat],
            |row| {
                let guest: Option<String> = row.get(3)?;
                Ok(Said {
                    user: row.get(0)?,
                    text: row.get(1)?,
                    files: usize::try_from(row.get::<_, i64>(2)?).unwrap_or_default(),
                    guest: guest.and_then(|guest| serde_json::from_str(&guest).ok()),
                    poke: row.get(4)?,
                })
            },
        )
    }

    /// Keeps the first `keep` messages of `chat`, and `add` after them.
    pub(super) fn say(&self, chat: i64, keep: usize, add: &[Said]) -> Result<()> {
        self.run("DELETE FROM messages WHERE chat = ? AND at >= ?", params![
            chat,
            count(keep)
        ])?;
        for (said, at) in add.iter().zip(keep..) {
            let guest = said.guest.as_ref();
            let guest = guest.and_then(|guest| serde_json::to_string(guest).ok());
            self.run(
                "INSERT INTO messages (chat, at, user, text, files, guest)
                 VALUES (?, ?, ?, ?, ?, ?)",
                params![
                    chat,
                    count(at),
                    said.user,
                    said.text,
                    count(said.files),
                    guest
                ],
            )?;
            if let Some(by) = &said.poke
                && said.user
                && said.guest.is_none()
            {
                self.run(
                    "INSERT INTO pokes (chat, at, by) VALUES (?, ?, ?)",
                    params![chat, count(at), by],
                )?;
            }
        }
        Ok(())
    }

    /// Has the search find `chat` by its title and `said`, all of it.
    pub(super) fn index(&self, chat: i64, title: &str, said: &[&Said]) -> Result<()> {
        let mut text = String::new();
        words::plain(title, &mut text);
        for said in said {
            words::plain(&said.text, &mut text);
        }
        self.run("DELETE FROM words WHERE rowid = ?", [chat])?;
        self.run("INSERT INTO words (rowid, text) VALUES (?, ?)", params![
            chat, text
        ])?;
        Ok(())
    }

    /// Deletes the chat `n` and all that was said in it.
    pub(super) fn delete(&self, n: i64) -> Result<()> {
        self.run("DELETE FROM words WHERE rowid = ?", [n])?;
        self.run("DELETE FROM chats WHERE n = ?", [n])?;
        Ok(())
    }

    /// Clears what deleted chats left in the index and in SQLite's own log.
    pub(super) fn purge(&self) -> Result<()> {
        self.run("INSERT INTO words (words) VALUES ('optimize')", [])?;
        self.sqlite
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    pub(super) fn setting(&self, name: &str) -> Result<Option<i64>> {
        self.one("SELECT value FROM settings WHERE name = ?", [name], |row| {
            row.get(0)
        })
    }

    pub(super) fn set(&self, name: &str, value: i64) -> Result<()> {
        self.run(
            "INSERT INTO settings (name, value) VALUES (?1, ?2)
             ON CONFLICT (name) DO UPDATE SET value = ?2",
            params![name, value],
        )?;
        Ok(())
    }
}

/// A time as SQLite holds it.
pub(super) fn sql(time: u64) -> i64 {
    i64::try_from(time).unwrap_or(i64::MAX)
}

pub(super) fn time(sql: i64) -> u64 {
    u64::try_from(sql).unwrap_or_default()
}

/// A count as SQLite holds it.
pub(super) fn count(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}
