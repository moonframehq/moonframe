//! OpenCode: one SQLite database, opened read only.

use {
    super::{App, Chat, Found},
    crate::text,
    rusqlite::{Connection, OpenFlags},
    std::{path::Path, time::Duration},
};

/// How many messages from either end of a chat are looked at.
const NEAR: usize = 20;

fn open(path: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let database = Connection::open_with_flags(path, flags)?;
    database.busy_timeout(Duration::from_millis(500))?;
    Ok(database)
}

pub(super) fn find(path: &Path) -> Vec<Found> {
    let look = || -> rusqlite::Result<Vec<Found>> {
        let database = open(path)?;
        // One with a parent is a sub-agent's.
        let mut rows = database.prepare(
            "SELECT id, time_updated FROM session
             WHERE parent_id IS NULL AND time_archived IS NULL",
        )?;
        let found = rows.query_map([], |row| {
            Ok(Found {
                app: App::OpenCode,
                path: path.to_owned(),
                key: row.get(0)?,
                updated: row.get(1)?,
            })
        })?;
        found.collect()
    };
    if path.is_file() {
        look().unwrap_or_default()
    } else {
        Vec::new()
    }
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let database = open(&one.path).ok()?;
    let (cwd, title): (String, String) = database
        .query_row(
            "SELECT directory, title FROM session WHERE id = ?1",
            [&one.key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .ok()?;
    // Through the messages' own index: a database may be gigabytes, and a
    // chat's parts hold all its tools ever answered.
    let said = |role: &str, order: &str| -> Option<String> {
        let mut messages = database
            .prepare_cached(&format!(
                "SELECT id FROM (SELECT id, data, time_created FROM message
                                 WHERE session_id = ?1
                                 ORDER BY time_created {order} LIMIT {NEAR})
                 WHERE json_extract(data, '$.role') = ?2 ORDER BY time_created {order}"
            ))
            .ok()?;
        let mut parts = database
            .prepare_cached(
                "SELECT json_extract(data, '$.text') FROM part
                 WHERE message_id = ?1 AND json_extract(data, '$.type') = 'text'
                 ORDER BY id LIMIT 1",
            )
            .ok()?;
        let ids = messages
            .query_map([&one.key, role], |row| row.get::<_, String>(0))
            .ok()?;
        ids.flatten()
            .find_map(|id| parts.query_row([&id], |row| row.get(0)).ok())
    };
    // Its name until it has one says only when it began.
    let title = if title.starts_with("New session - ") {
        text::typed(&said("user", "ASC")?)?
    } else {
        text::shown(&title)?
    };
    Some(Chat {
        session: one.key.clone(),
        cwd,
        title,
        reply: said("assistant", "DESC").and_then(|said| text::shown(&said)),
    })
}
