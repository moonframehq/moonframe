//! Saves an app can trust, for the player of an exported window: opening
//! fails rather than starting afresh, what the app was sent with is written
//! once, and a save counts only once SQLite committed it. [`crate::Store`] is
//! for apps that had rather run without saving.
//!
//! [`DurableStore`] does everything that waits, on a worker before the window
//! opens. The window then has [`DurablePersist`] and [`DurableHandle`], which
//! answer from memory and never wait for the disk.

// keep-sorted start
mod saver;
// keep-sorted end

pub use saver::{DurableHandle, DurablePersist, SaveStatus};
use {
    crate::{Table, connect, json, prepare, writer},
    moonframe_core::{Data, part_state_key},
    rusqlite::{Connection, TransactionBehavior},
    serde_json::Value,
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
        sync::Arc,
    },
};

/// There once [`DurableStore::initialize`] committed. Not one of
/// [`crate::MIGRATIONS`], as no other app's database has it.
const MARKER: &str = "initialized";

/// Every row kept, as read or as last saved.
type Kept = BTreeMap<(Table, String), Arc<Data>>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] crate::Error),
    #[error("{} was saved by a newer version of this app", .0.display())]
    Newer(PathBuf),
    #[error("{} cannot be written to", .0.display())]
    ReadOnly(PathBuf),
    #[error("the saved data cannot be read: {0}")]
    Read(rusqlite::Error),
    #[error("the saved value of `{0}` cannot be read")]
    Unreadable(String),
    #[error("the saved data cannot be written: {0}")]
    Write(rusqlite::Error),
    #[error("the database holds data this app did not start with, and was left as it is")]
    Unmarked,
    #[error("the database was not initialized")]
    Uninitialized,
    #[error("`{0}` does not name a part of the window")]
    Part(String),
    #[error("the first values of `{0}` hold more than a part may keep")]
    TooLarge(String),
}

/// What [`DurableStore::initialize`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Initialized {
    // keep-sorted start
    /// An earlier run did it; nothing was written.
    AlreadyInitialized,
    /// The first values are in, however few.
    Seeded,
    // keep-sorted end
}

/// An open database that takes writes.
#[derive(Debug)]
pub struct DurableStore {
    connection: Connection,
}

impl DurableStore {
    /// Opens (or creates) the database at `path`. One that cannot be read or
    /// written is an error, and is left as it is.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let mut connection = connect(path)?;
        if prepare(&mut connection, true)? {
            return Err(Error::Newer(path.to_owned()));
        }
        // SQLite quietly opens a file it may not write to for reading.
        if connection.is_readonly("main").map_err(Error::Read)? {
            return Err(Error::ReadOnly(path.to_owned()));
        }
        // An acknowledged save outlasts a power cut too. Only the writer's
        // thread waits for it.
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(Error::Write)?;
        Ok(Self { connection })
    }

    /// Writes the values the app was sent with, by part of `module`
    /// (`Seed::parts`), and a marker, all or nothing. With the marker there,
    /// `parts` is not looked at, so a later version's never fill a gap.
    pub fn initialize(
        &mut self,
        module: &str,
        parts: &BTreeMap<String, Value>,
    ) -> Result<Initialized, Error> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(Error::Write)?;
        if marked(&transaction)? {
            return Ok(Initialized::AlreadyInitialized);
        }
        let holds_data = transaction
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM state) OR EXISTS (SELECT 1 FROM topics)",
                [],
                |row| row.get(0),
            )
            .map_err(Error::Read)?;
        if holds_data {
            return Err(Error::Unmarked);
        }
        let mut rows = writer::Rows::new();
        for (part, value) in parts {
            let key = part_state_key(module, part).ok_or_else(|| Error::Part(part.clone()))?;
            let text = value.to_string();
            // What could not be read back would keep the app from opening.
            if json::from_text(&text).is_none() {
                return Err(Error::TooLarge(part.clone()));
            }
            rows.insert((Table::State, key), Some(text));
        }
        writer::write_rows(&transaction, &[], &rows)
            .and_then(|()| {
                transaction.execute_batch(&format!("CREATE TABLE {MARKER} (module TEXT NOT NULL)"))
            })
            .and_then(|()| {
                transaction.execute(&format!("INSERT INTO {MARKER} VALUES (?1)"), [module])
            })
            .and_then(|_| transaction.commit())
            .map_err(Error::Write)?;
        Ok(Initialized::Seeded)
    }

    /// Reads everything kept and starts the thread that saves. One value that
    /// cannot be read is an error: a default in its place would be saved
    /// over it.
    pub fn preload(self) -> Result<DurablePersist, Error> {
        if !marked(&self.connection)? {
            return Err(Error::Uninitialized);
        }
        let mut kept = Kept::new();
        for (table, sql) in [
            (Table::State, "SELECT key, value FROM state"),
            (Table::Topics, "SELECT name, value FROM topics"),
        ] {
            let mut statement = self.connection.prepare(sql).map_err(Error::Read)?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(Error::Read)?;
            for row in rows {
                let (key, text) = row.map_err(Error::Read)?;
                let Some(data) = json::from_text(&text) else {
                    return Err(Error::Unreadable(key));
                };
                kept.insert((table, key), Arc::new(data));
            }
        }
        DurablePersist::start(self.connection, kept)
    }
}

fn marked(connection: &Connection) -> Result<bool, Error> {
    connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            [MARKER],
            |row| row.get(0),
        )
        .map_err(Error::Read)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
