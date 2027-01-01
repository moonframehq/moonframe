//! OpenCode: one SQLite database, opened read only. OpenCode 2 keeps its chats
//! in tables of its own (`session_v2`, `session_message`, `session_part`) beside
//! those of OpenCode 1 (`session`, `message`, `part`), and copies an older chat
//! only as it is opened: both are read, the newer where a chat is in the two.

use {
    super::{App, Chat, Each, Found, Look},
    crate::text,
    rusqlite::{Connection, OpenFlags, OptionalExtension},
    std::{collections::HashSet, path::Path, sync::atomic::Ordering, time::Duration},
};

/// How many messages from either end of a chat are looked at.
const NEAR: usize = 20;

/// The tables a chat is in.
#[derive(Clone, Copy)]
enum Kept {
    // keep-sorted start
    One,
    Two,
    // keep-sorted end
}

impl Kept {
    /// The newest first.
    const ALL: &'static [Self] = &[Self::Two, Self::One];

    /// The table of its sessions.
    fn sessions(self) -> &'static str {
        match self {
            Self::One => "session",
            Self::Two => "session_v2",
        }
    }

    /// Where the chat `id` is; the newer tables first.
    fn of(database: &Connection, id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kept| {
            let one = format!("SELECT 1 FROM {} WHERE id = ?1", kept.sessions());
            let found = database.query_row(&one, [id], |_| Ok(()));
            found.optional().is_ok_and(|found| found.is_some())
        })
    }

    /// The messages of a chat, `(id, whether the user wrote it, text)`, the
    /// text being there where the message holds it itself.
    fn messages(self, order: &str) -> String {
        match self {
            Self::One => format!(
                "SELECT id, json_extract(data, '$.role') = 'user', NULL FROM message
                 WHERE session_id = ?1 AND json_extract(data, '$.role') IN ('user', 'assistant')
                 ORDER BY time_created {order}, id {order}"
            ),
            Self::Two => format!(
                "SELECT id, type = 'user', json_extract(data, '$.text') FROM session_message
                 WHERE session_id = ?1 AND type IN ('user', 'assistant') ORDER BY seq {order}"
            ),
        }
    }

    /// The texts of the message `?1`, in order. An answer of OpenCode 2 has
    /// them in itself, or in parts of its own while it is written.
    fn texts(self) -> &'static str {
        match self {
            Self::One => {
                "SELECT json_extract(data, '$.text') FROM part
                 WHERE message_id = ?1 AND json_extract(data, '$.type') = 'text'
                   AND json_extract(data, '$.synthetic') IS NOT 1 ORDER BY id"
            },
            Self::Two => {
                "SELECT text FROM (
                   SELECT 0 AS kept, item.key AS at, json_extract(item.value, '$.text') AS text
                     FROM session_message, json_each(session_message.data, '$.content') AS item
                    WHERE session_message.id = ?1 AND json_extract(item.value, '$.type') = 'text'
                   UNION ALL
                   SELECT 1, ordinal, json_extract(data, '$.text') FROM session_part
                    WHERE message_id = ?1 AND type = 'text')
                 ORDER BY kept, at"
            },
        }
    }
}

fn open(path: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let database = Connection::open_with_flags(path, flags)?;
    database.busy_timeout(Duration::from_millis(500))?;
    Ok(database)
}

pub(super) fn find(path: &Path) -> Vec<Found> {
    if !path.is_file() {
        return Vec::new();
    }
    let Ok(database) = open(path) else {
        return Vec::new();
    };
    let mut known = HashSet::new();
    let mut found = Vec::new();
    for kept in Kept::ALL {
        // One of the two is not there: OpenCode 1 never ran here, or 2.
        let _ = sessions(&database, *kept, path, &mut known, &mut found);
    }
    found
}

/// Adds the chats `kept` has to `found`, but those `known` already.
fn sessions(
    database: &Connection,
    kept: Kept,
    path: &Path,
    known: &mut HashSet<String>,
    found: &mut Vec<Found>,
) -> rusqlite::Result<()> {
    // One with a parent is a sub-agent's.
    let mut rows = database.prepare(&format!(
        "SELECT id, time_updated, parent_id IS NULL AND time_archived IS NULL FROM {}",
        kept.sessions()
    ))?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        // One archived since it was copied stays hidden.
        if !known.insert(key.clone()) || !row.get::<_, bool>(2)? {
            continue;
        }
        found.push(Found {
            app: App::OpenCode,
            path: path.to_owned(),
            key,
            updated: row.get(1)?,
            host: None,
        });
    }
    Ok(())
}

pub(super) fn said(one: &Found, look: &Look, each: &mut Each<'_>) {
    let mut tell = || -> rusqlite::Result<()> {
        let database = open(&one.path)?;
        let Some(kept) = Kept::of(&database, &one.key) else {
            return Ok(());
        };
        let mut messages = database.prepare(&kept.messages("ASC"))?;
        let mut parts = database.prepare(kept.texts())?;
        let mut rows = messages.query([&one.key])?;
        while let Some(row) = rows.next()? {
            if look.stopped.load(Ordering::Relaxed) {
                return Ok(());
            }
            let (id, user, text): (String, bool, Option<String>) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            if let Some(text) = text {
                if !each(user, &text) {
                    return Ok(());
                }
                continue;
            }
            let mut said = parts.query([&id])?;
            while let Some(part) = said.next()? {
                let text: Option<String> = part.get(0)?;
                if text.is_some_and(|text| !each(user, &text)) {
                    return Ok(());
                }
            }
        }
        Ok(())
    };
    // One that can't be read says nothing, as a file cut short does.
    let _ = tell();
}

/// What the user said first in a chat, or its agent last.
fn near(
    database: &Connection,
    kept: Kept,
    id: &str,
    user: bool,
) -> rusqlite::Result<Option<String>> {
    // Through the messages' own index: a database may be gigabytes, and a
    // chat's parts hold all its tools ever answered.
    let order = if user {
        "ASC"
    } else {
        "DESC"
    };
    let mut messages =
        database.prepare_cached(&format!("{} LIMIT {NEAR}", kept.messages(order)))?;
    let mut parts = database.prepare_cached(kept.texts())?;
    let mut rows = messages.query([id])?;
    while let Some(row) = rows.next()? {
        if row.get::<_, bool>(1)? != user {
            continue;
        }
        if let Some(text) = row.get(2)? {
            return Ok(Some(text));
        }
        let id: String = row.get(0)?;
        let mut said = parts.query([&id])?;
        while let Some(part) = said.next()? {
            if let Some(text) = part.get(0)? {
                return Ok(Some(text));
            }
        }
    }
    Ok(None)
}

/// Sub-agents' chats are not among those found.
pub(super) fn cwd(one: &Found) -> Option<String> {
    let database = open(&one.path).ok()?;
    let kept = Kept::of(&database, &one.key)?;
    let directory = format!("SELECT directory FROM {} WHERE id = ?1", kept.sessions());
    database
        .query_row(&directory, [&one.key], |row| row.get(0))
        .ok()
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let database = open(&one.path).ok()?;
    let kept = Kept::of(&database, &one.key)?;
    let (cwd, title): (String, Option<String>) = database
        .query_row(
            &format!(
                "SELECT directory, title FROM {} WHERE id = ?1",
                kept.sessions()
            ),
            [&one.key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .ok()?;
    let said = |user| near(&database, kept, &one.key, user).ok().flatten();
    // Its name until it has one says only when it began.
    let named = title.filter(|title| !title.starts_with("New session - "));
    let title = match named.as_deref().and_then(text::shown) {
        Some(title) => title,
        None => text::typed(&said(true)?)?,
    };
    Some(Chat {
        session: one.key.clone(),
        cwd,
        title,
        reply: said(false).and_then(|said| text::shown(&said)),
    })
}
