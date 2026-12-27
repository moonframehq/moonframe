//! The boards in their file, which only the app that keeps them opens. A
//! change is there whole, or not at all.

use {
    crate::{
        board::{Board, Draft, Entry, Item, State},
        threads::{Noted, Threads},
    },
    rusqlite::{Connection, OptionalExtension as _, TransactionBehavior, params},
    serde_json::{Value, json},
    std::path::Path,
};

/// One step per version of the file; never change one that shipped.
const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE boards (
        id TEXT PRIMARY KEY, title TEXT NOT NULL, kind TEXT NOT NULL,
        revision INTEGER NOT NULL, floor INTEGER NOT NULL,
        -- Windows that showed it: each names what it makes after its number.
        views INTEGER NOT NULL DEFAULT 0
    ) WITHOUT ROWID;
    CREATE TABLE items (
        board TEXT NOT NULL, id TEXT NOT NULL, body TEXT NOT NULL,
        PRIMARY KEY (board, id)
    ) WITHOUT ROWID;
    CREATE TABLE log (
        board TEXT NOT NULL, n INTEGER NOT NULL, state TEXT NOT NULL, body TEXT NOT NULL,
        PRIMARY KEY (board, n)
    ) WITHOUT ROWID;
    -- The chats that may use a board.
    CREATE TABLE chats (
        chat TEXT NOT NULL, board TEXT NOT NULL,
        PRIMARY KEY (chat, board)
    ) WITHOUT ROWID;
",
    "
    -- What is said about its shapes, by number.
    CREATE TABLE threads (
        board TEXT NOT NULL, n INTEGER NOT NULL, body TEXT NOT NULL,
        PRIMARY KEY (board, n)
    ) WITHOUT ROWID;
",
];

pub(crate) struct Store {
    db: Connection,
}

type Told<T> = Result<T, String>;

fn told(error: impl std::fmt::Display) -> String {
    format!("the boards could not be read or written: {error}")
}

fn number(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

impl Store {
    pub(crate) fn open(path: &Path) -> Told<Self> {
        let mut db = Connection::open(path).map_err(told)?;
        ready(&mut db).map_err(told)?;
        Ok(Self { db })
    }

    pub(crate) fn has(&self, id: &str) -> Told<bool> {
        self.db
            .prepare_cached("SELECT 1 FROM boards WHERE id = ?1")
            .and_then(|mut ask| ask.exists([id]))
            .map_err(told)
    }

    /// Every board by its title, and whether `chat` may use it.
    pub(crate) fn list(&self, chat: &str) -> Told<Vec<Value>> {
        let mut ask = self
            .db
            .prepare_cached(
                "SELECT id, title, kind, revision,
                    EXISTS (SELECT 1 FROM chats WHERE chat = ?1 AND board = boards.id)
                 FROM boards ORDER BY title, id",
            )
            .map_err(told)?;
        let rows = ask.query_map([chat], |row| {
            Ok(json!({
                "id": row.get::<_, String>(0)?, "title": row.get::<_, String>(1)?,
                "kind": row.get::<_, String>(2)?, "revision": row.get::<_, i64>(3)?,
                "yours": row.get::<_, bool>(4)?,
            }))
        });
        rows.and_then(Iterator::collect).map_err(told)
    }

    pub(crate) fn make(&mut self, board: &Board, chat: &str) -> Told<()> {
        let mut make = || {
            let tx = self.db.transaction()?;
            tx.execute(
                "INSERT INTO boards (id, title, kind, revision, floor) VALUES (?1, ?2, ?3, 0, 0)",
                [&board.id, &board.title, &board.kind],
            )?;
            tx.execute("INSERT OR IGNORE INTO chats VALUES (?1, ?2)", [
                chat, &board.id,
            ])?;
            tx.commit()
        };
        make().map_err(told)
    }

    /// The revision a board is at, if there is one.
    pub(crate) fn revision(&self, id: &str) -> Told<Option<u64>> {
        self.db
            .prepare_cached("SELECT revision FROM boards WHERE id = ?1")
            .and_then(|mut ask| ask.query_row([id], |row| row.get::<_, i64>(0)).optional())
            .map(|revision| revision.map(i64::cast_unsigned))
            .map_err(told)
    }

    pub(crate) fn read(&self, id: &str) -> Told<Option<Board>> {
        let head = self
            .db
            .query_row(
                "SELECT title, kind, revision, floor FROM boards WHERE id = ?1",
                [id],
                |row| {
                    let (title, kind): (String, String) = (row.get(0)?, row.get(1)?);
                    let mut board = Board::new(id, &title, &kind);
                    board.revision = row.get::<_, i64>(2)?.cast_unsigned();
                    board.floor = row.get::<_, i64>(3)?.cast_unsigned();
                    Ok(board)
                },
            )
            .optional()
            .map_err(told)?;
        let Some(head) = head else {
            return Ok(None);
        };
        let mut items = Vec::new();
        for (name, body) in self.pairs("SELECT id, body FROM items WHERE board = ?1", id)? {
            let item: Item = serde_json::from_str(&body).map_err(told)?;
            items.push((name, body.len(), item));
        }
        let mut entries = Vec::new();
        let log = "SELECT state, body FROM log WHERE board = ?1 ORDER BY n";
        for (state, body) in self.pairs(log, id)? {
            let entry: Entry = serde_json::from_str(&body).map_err(told)?;
            let state: State = serde_json::from_value(state.into()).map_err(told)?;
            entries.push(Entry { state, ..entry });
        }
        let mut threads = Vec::new();
        let all = "SELECT n, body FROM threads WHERE board = ?1";
        let mut ask = self.db.prepare_cached(all).map_err(told)?;
        let rows = ask.query_map([id], |row| row.get::<_, String>(1));
        let rows: Vec<String> = rows.and_then(Iterator::collect).map_err(told)?;
        for body in rows {
            threads.push(serde_json::from_str(&body).map_err(told)?);
        }
        let mut board = Board::kept(head, items, entries);
        board.threads = Threads::kept(threads);
        Ok(Some(board))
    }

    fn pairs(&self, sql: &str, id: &str) -> Told<Vec<(String, String)>> {
        let mut ask = self.db.prepare_cached(sql).map_err(told)?;
        let rows = ask.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)));
        rows.and_then(Iterator::collect).map_err(told)
    }

    /// Writes what `draft` changed of `board`.
    pub(crate) fn write(&mut self, board: &str, draft: &Draft) -> Told<()> {
        let entry = draft.entry.as_ref();
        let entry = entry
            .map(|entry| Ok((entry.n, name(entry.state), serde_json::to_string(entry)?)))
            .transpose()
            .map_err(|error: serde_json::Error| told(error))?;
        let mut write = || {
            let tx = self
                .db
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            {
                tx.prepare_cached("UPDATE boards SET revision = ?2 WHERE id = ?1")?
                    .execute(params![board, number(draft.revision)])?;
                let mut item =
                    tx.prepare_cached("INSERT OR REPLACE INTO items VALUES (?1, ?2, ?3)")?;
                for (id, body) in &draft.bodies {
                    item.execute([board, id, body])?;
                }
                let mut state =
                    tx.prepare_cached("UPDATE log SET state = ?3 WHERE board = ?1 AND n = ?2")?;
                for (n, now) in &draft.states {
                    state.execute(params![board, number(*n), name(*now)])?;
                }
                if let Some((n, state, body)) = &entry {
                    tx.prepare_cached("INSERT INTO log VALUES (?1, ?2, ?3, ?4)")?
                        .execute(params![board, number(*n), state, body])?;
                }
            }
            tx.commit()
        };
        write().map_err(told)
    }

    /// Writes what was said on `board`, which makes it `revision`.
    pub(crate) fn note(&mut self, board: &str, revision: u64, noted: &Noted) -> Told<()> {
        let body = serde_json::to_string(&noted.thread).map_err(told)?;
        let mut write = || {
            let tx = self
                .db
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.prepare_cached("UPDATE boards SET revision = ?2 WHERE id = ?1")?
                .execute(params![board, number(revision)])?;
            for n in &noted.gone {
                tx.prepare_cached("DELETE FROM threads WHERE board = ?1 AND n = ?2")?
                    .execute(params![board, number(*n)])?;
            }
            tx.prepare_cached("INSERT OR REPLACE INTO threads VALUES (?1, ?2, ?3)")?
                .execute(params![board, number(noted.thread.n), body])?;
            tx.commit()
        };
        write().map_err(told)
    }

    /// Drops the log before `n`, and items removed long ago.
    pub(crate) fn drop_old(&mut self, board: &Board, n: Option<u64>, items: &[String]) -> Told<()> {
        if n.is_none() && items.is_empty() {
            return Ok(());
        }
        let mut sweep = || {
            let tx = self.db.transaction()?;
            if let Some(n) = n {
                tx.prepare_cached("DELETE FROM log WHERE board = ?1 AND n < ?2")?
                    .execute(params![board.id, number(n)])?;
            }
            for id in items {
                tx.prepare_cached("DELETE FROM items WHERE board = ?1 AND id = ?2")?
                    .execute([&board.id, id])?;
            }
            tx.prepare_cached("UPDATE boards SET floor = ?2 WHERE id = ?1")?
                .execute(params![board.id, number(board.floor)])?;
            tx.commit()
        };
        sweep().map_err(told)
    }

    /// The number of one more window that shows it.
    pub(crate) fn view(&self, id: &str) -> Told<i64> {
        self.db
            .query_row(
                "UPDATE boards SET views = views + 1 WHERE id = ?1 RETURNING views",
                [id],
                |row| row.get(0),
            )
            .map_err(told)
    }

    pub(crate) fn remove(&mut self, id: &str) -> Told<()> {
        let mut remove = || {
            let tx = self.db.transaction()?;
            for sql in [
                "DELETE FROM items WHERE board = ?1",
                "DELETE FROM log WHERE board = ?1",
                "DELETE FROM chats WHERE board = ?1",
                "DELETE FROM threads WHERE board = ?1",
                "DELETE FROM boards WHERE id = ?1",
            ] {
                tx.execute(sql, [id])?;
            }
            tx.commit()
        };
        remove().map_err(told)
    }

    // Who may ------------------------------------------------------------------

    pub(crate) fn allowed(&self, chat: &str, board: &str) -> Told<bool> {
        self.db
            .prepare_cached("SELECT 1 FROM chats WHERE chat = ?1 AND board = ?2")
            .and_then(|mut ask| ask.exists([chat, board]))
            .map_err(told)
    }

    pub(crate) fn allow(&self, chat: &str, board: &str) -> Told<()> {
        self.db
            .execute("INSERT OR IGNORE INTO chats VALUES (?1, ?2)", [chat, board])
            .map(drop)
            .map_err(told)
    }

    /// `chat` is over, or another has its name.
    pub(crate) fn revoke(&self, chat: &str) -> Told<()> {
        self.db
            .execute("DELETE FROM chats WHERE chat = ?1", [chat])
            .map(drop)
            .map_err(told)
    }
}

fn name(state: State) -> &'static str {
    match state {
        State::Done => "done",
        State::Over => "over",
        State::Undone => "undone",
    }
}

fn ready(db: &mut Connection) -> rusqlite::Result<()> {
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "NORMAL")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: u32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    for (step, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", step as i64 + 1)?;
    }
    tx.commit()
}
