//! What no one else keeps: the memory in use over time, and which chats there
//! were. No title, folder or word of a chat is in it.

use {
    crate::{chats::Chat, memory::Memory},
    rusqlite::{Connection, OptionalExtension as _, params},
    std::{path::Path, time::Duration},
};

/// Longer than the longest range and the one before it.
pub(crate) const KEPT: i64 = 62 * 86_400_000;
/// Memory is kept once for each of these: two windows' apps, or the page
/// opened again, replace what was there.
const SLOT: i64 = 5 * 60_000;
/// Applied in order. Only append.
const MIGRATIONS: &[&str] = &["
    CREATE TABLE memory (
        at      INTEGER PRIMARY KEY,
        agents  INTEGER NOT NULL,
        app     INTEGER NOT NULL,
        helpers INTEGER NOT NULL
    );
    CREATE TABLE chats (
        agent   TEXT NOT NULL,
        session TEXT NOT NULL,
        since   INTEGER NOT NULL,
        seen    INTEGER NOT NULL,
        PRIMARY KEY (agent, session)
    ) WITHOUT ROWID;"];

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    // keep-sorted start
    #[error("cannot make the metrics folder: {0}")]
    Folder(#[from] std::io::Error),
    #[error("a newer version of the app wrote the metrics")]
    Newer,
    #[error("the metrics cannot be read: {0}")]
    Sql(#[from] rusqlite::Error),
    // keep-sorted end
}

pub(crate) struct Store {
    connection: Connection,
}

impl Store {
    pub(crate) fn open(path: &Path) -> Result<Self, Error> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        let change =
            connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version: u32 = change.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let steps = usize::try_from(version)
            .ok()
            .and_then(|done| MIGRATIONS.get(done..))
            .ok_or(Error::Newer)?;
        for step in steps {
            change.execute_batch(step)?;
        }
        change.pragma_update(None, "user_version", MIGRATIONS.len() as i64)?;
        change.commit()?;
        Ok(Self { connection })
    }

    /// Keeps what is there `now`, and drops what is too old to show.
    pub(crate) fn keep(
        &mut self,
        now: i64,
        memory: Option<&Memory>,
        chats: &[Chat],
    ) -> Result<(), Error> {
        let change = self.connection.transaction()?;
        if let Some(memory) = memory {
            change.execute(
                "INSERT OR REPLACE INTO memory (at, agents, app, helpers) VALUES (?1, ?2, ?3, ?4)",
                params![
                    now - now.rem_euclid(SLOT),
                    memory.agents,
                    memory.app,
                    memory.helpers
                ],
            )?;
        }
        for chat in chats {
            change.execute(
                "INSERT INTO chats (agent, session, since, seen) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT DO UPDATE SET since = MIN(since, excluded.since), seen = excluded.seen",
                params![chat.agent, chat.session, chat.since, now],
            )?;
        }
        change.execute("DELETE FROM memory WHERE at < ?1", [now - KEPT])?;
        change.execute("DELETE FROM chats WHERE seen < ?1", [now - KEPT])?;
        change.commit()?;
        Ok(())
    }

    pub(crate) fn chats(&self) -> Result<Vec<Chat>, Error> {
        let mut query = self
            .connection
            .prepare_cached("SELECT agent, session, since FROM chats ORDER BY agent, session")?;
        let chats = query.query_map([], |row| {
            Ok(Chat {
                agent: row.get(0)?,
                session: row.get(1)?,
                since: row.get(2)?,
            })
        })?;
        Ok(chats.collect::<Result<_, _>>()?)
    }

    /// The memory from `since` to `until`, oldest first.
    pub(crate) fn memory(&self, since: i64, until: i64) -> Result<Vec<(i64, Memory)>, Error> {
        let mut query = self.connection.prepare_cached(
            "SELECT at, agents, app, helpers FROM memory WHERE at BETWEEN ?1 AND ?2 ORDER BY at",
        )?;
        let looks = query.query_map([since, until], |row| {
            Ok((row.get(0)?, Memory {
                agents: row.get(1)?,
                app: row.get(2)?,
                helpers: row.get(3)?,
            }))
        })?;
        Ok(looks.collect::<Result<_, _>>()?)
    }

    /// When the memory was first looked at, of what is kept.
    pub(crate) fn began(&self) -> Result<Option<i64>, Error> {
        let mut query = self
            .connection
            .prepare_cached("SELECT at FROM memory ORDER BY at LIMIT 1")?;
        Ok(query.query_row([], |row| row.get(0)).optional()?)
    }
}
