//! The streams, their events and each follower's place, in SQLite.
//!
//! Every change is one transaction, so another copy of the app on the same
//! file never gives a number twice, and claims an event before it tells of
//! it.

use {
    crate::Event,
    rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension as _, Transaction, params},
    std::{
        collections::BTreeMap,
        path::Path,
        time::{Duration, Instant},
    },
};

const DAY: i64 = 24 * 3600;
/// Events kept of a stream, and for how long. The newest always is.
pub(crate) const MAX_EVENTS: i64 = 1000;
const MAX_AGE: i64 = 30 * DAY;
/// Bytes of data kept of a stream.
pub(crate) const MAX_BYTES: i64 = 4 * 1024 * 1024;
/// Keys are known for longer than their events, for a late retry.
const MAX_KEYS: i64 = 10_000;
const KEY_AGE: i64 = 90 * DAY;
/// Streams a mod has. Past it, one unused for `MAX_AGE` makes room.
pub(crate) const MAX_STREAMS: i64 = 32;
/// Streams a mod follows, its instances and components counted with it.
pub(crate) const MAX_FOLLOWS: i64 = 64;
/// A place nobody came back to, or was told of an event at, is forgotten.
const PLACE_AGE: i64 = 180 * DAY;
/// Times an event is told before it is set aside.
pub(crate) const MAX_ATTEMPTS: i64 = 8;
/// Seconds before an event not acknowledged comes again: twice as long each
/// time, up to the longest.
const FIRST_WAIT: i64 = 30;
const LONGEST_WAIT: i64 = 3600;

/// The schema, a step for each version: only ever add one.
const MIGRATIONS: &[&str] = &[
    "
CREATE TABLE streams (
    name TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    -- The package the newest event came from, or none.
    package TEXT NOT NULL,
    last INTEGER NOT NULL DEFAULT 0,
    bytes INTEGER NOT NULL DEFAULT 0,
    at INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX owned ON streams (owner);
CREATE TABLE events (
    stream TEXT NOT NULL,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    data TEXT NOT NULL,
    UNIQUE (stream, seq)
);
CREATE TABLE keys (
    stream TEXT NOT NULL,
    key TEXT NOT NULL,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (stream, key)
) WITHOUT ROWID;
CREATE INDEX oldest_keys ON keys (stream, seq);
-- `seen` is the place: handled up to it. `tried` is the event told since,
-- `attempts` times, which comes again at `due`.
CREATE TABLE follows (
    follower TEXT NOT NULL,
    stream TEXT NOT NULL,
    owner TEXT NOT NULL,
    seen INTEGER NOT NULL,
    tried INTEGER NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 0,
    due INTEGER NOT NULL DEFAULT 0,
    aside INTEGER NOT NULL DEFAULT 0,
    at INTEGER NOT NULL,
    PRIMARY KEY (follower, stream)
) WITHOUT ROWID;
-- The package each mod came from, as it last asked.
CREATE TABLE mods (
    name TEXT PRIMARY KEY,
    package TEXT NOT NULL
) WITHOUT ROWID;
",
    // Since when the plugin is gone or off, if it is.
    "ALTER TABLE streams ADD COLUMN gone INTEGER;
     CREATE INDEX of_package ON streams (package);",
    // Where the follower began: it was never told of what is up to there.
    // Nobody knows where the ones already there began, so nothing up to their
    // place is said to have reached them.
    "ALTER TABLE follows ADD COLUMN start INTEGER NOT NULL DEFAULT 0;
UPDATE follows SET start = seen;",
];

/// How long another copy of the app may hold the file.
const BUSY: Duration = Duration::from_secs(5);

pub(crate) struct Store(Connection);

/// Where an event went.
#[derive(Debug, PartialEq)]
pub(crate) struct Published {
    pub(crate) seq: i64,
    /// Its key was known: nothing was added.
    pub(crate) again: bool,
}

/// A follower's place in a stream.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Place {
    pub(crate) seen: i64,
    tried: i64,
    attempts: i64,
    due: i64,
    /// Events set aside since it follows.
    pub(crate) aside: i64,
}

/// The mod that publishes, and the package it comes from, empty for one of the
/// app's or the user's own.
#[derive(Clone, Copy)]
pub(crate) struct Publisher<'a> {
    pub(crate) owner: &'a str,
    pub(crate) package: &'a str,
}

/// What a follower is to be told now.
#[derive(Debug, PartialEq)]
pub(crate) enum Next {
    Tell {
        event: Event,
        attempt: i64,
        /// Events gone before it could hear them, just before this one.
        missed: i64,
        aside: i64,
        /// When it comes again unless it is acknowledged.
        due: i64,
    },
    /// The event `seq` failed too often: it is passed over.
    Aside { seq: i64, aside: i64 },
    /// Nothing before this time, in unix seconds.
    Wait(i64),
    /// Nothing until the stream has a new event.
    Nothing,
}

impl Store {
    pub(crate) fn open(path: &Path, now: i64) -> Result<Self, String> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        private(path).map_err(|error| format!("cannot open the events: {error}"))?;
        Connection::open(path)
            .and_then(|db| Self::ready(db, now))
            .map_err(|error| format!("cannot open the events: {error}"))
    }

    fn ready(mut db: Connection, now: i64) -> rusqlite::Result<Self> {
        db.busy_timeout(BUSY)?;
        wal(&db)?;
        // An answer says the event is on disk.
        db.pragma_update(None, "synchronous", "FULL")?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version: u32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        for (step, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", step as i64 + 1)?;
        }
        tx.execute("DELETE FROM follows WHERE at < ?1", [now - PLACE_AGE])?;
        tx.commit()?;
        Ok(Self(db))
    }

    /// To read only, for the rest of the app; `None` before the first event.
    pub(crate) fn peek(path: &Path) -> Result<Option<Self>, String> {
        if !path.exists() {
            return Ok(None);
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = Connection::open_with_flags(path, flags).map_err(told)?;
        db.busy_timeout(Duration::from_secs(2)).map_err(told)?;
        // Made a moment ago, by an app still opening it.
        let version: u32 = db
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(told)?;
        Ok((version > 0).then_some(Self(db)))
    }

    fn change<T>(
        &mut self,
        work: impl FnOnce(&Transaction<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(told)?;
        let done = work(&tx)?;
        tx.commit().map_err(told)?;
        Ok(done)
    }

    /// Adds an event to `stream`, one of `by`'s.
    pub(crate) fn publish(
        &mut self,
        by: Publisher<'_>,
        stream: &str,
        data: &str,
        key: Option<&str>,
        now: i64,
    ) -> Result<Published, String> {
        self.change(|tx| {
            // With the event: another copy of the app may have another package
            // of this name, and publish in between.
            if !by.package.is_empty() {
                settle(tx, by.owner, by.package)?;
            }
            if let Some(key) = key {
                let known: Option<i64> = tx
                    .query_row(
                        "SELECT seq FROM keys WHERE stream = ?1 AND key = ?2",
                        [stream, key],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(told)?;
                if let Some(seq) = known {
                    return Ok(Published { seq, again: true });
                }
            }
            room(tx, by, stream, now)?;
            let size = i64::try_from(data.len()).unwrap_or(i64::MAX);
            let seq: i64 = tx
                .query_row(
                    "INSERT INTO streams (name, owner, last, bytes, at, package)
                     VALUES (?1, ?2, 1, ?3, ?4, ?5)
                     ON CONFLICT (name) DO UPDATE
                        SET last = last + 1, bytes = bytes + ?3, at = ?4, package = ?5, gone = NULL
                     RETURNING last",
                    params![stream, by.owner, size, now, by.package],
                    |row| row.get(0),
                )
                .map_err(told)?;
            tx.execute(
                "INSERT INTO events (stream, seq, at, data) VALUES (?1, ?2, ?3, ?4)",
                params![stream, seq, now, data],
            )
            .map_err(told)?;
            if let Some(key) = key {
                tx.execute(
                    "INSERT INTO keys (stream, key, seq, at) VALUES (?1, ?2, ?3, ?4)",
                    params![stream, key, seq, now],
                )
                .map_err(told)?;
            }
            trim(tx, stream, seq, now).map_err(told)?;
            limits::squeeze(tx, by).map_err(told)?;
            Ok(Published { seq, again: false })
        })
    }

    /// Follows `stream` as `follower`, one of `owner`'s: from where it was,
    /// else from the first event kept (`start`) or the next one. What it was
    /// told and did not acknowledge is due at once when it is `back` after it
    /// was gone, else soon: one that follows each time it is told must not be
    /// told without end.
    pub(crate) fn follow(
        &mut self,
        follower: &str,
        owner: &str,
        stream: &str,
        start: bool,
        back: bool,
        now: i64,
    ) -> Result<Place, String> {
        self.change(|tx| {
            if let Some(place) = place(tx, follower, stream)? {
                let due = if back {
                    0
                } else {
                    place.due.min(now + FIRST_WAIT)
                };
                tx.execute(
                    "UPDATE follows SET due = ?3, at = ?4 WHERE follower = ?1 AND stream = ?2",
                    params![follower, stream, due, now],
                )
                .map_err(told)?;
                return Ok(Place { due, ..place });
            }
            let many: i64 = tx
                .query_row(
                    "SELECT count(*) FROM follows WHERE owner = ?1",
                    [owner],
                    |row| row.get(0),
                )
                .map_err(told)?;
            if many >= MAX_FOLLOWS {
                return Err(format!(
                    "`{owner}` follows {MAX_FOLLOWS} streams, the most there can be"
                ));
            }
            limits::room_to_follow(tx, owner)?;
            let seen: i64 = if start {
                // What went before it came is not missed.
                tx.query_row(
                    "SELECT coalesce((SELECT min(seq) - 1 FROM events WHERE stream = ?1),
                        (SELECT last FROM streams WHERE name = ?1), 0)",
                    [stream],
                    |row| row.get(0),
                )
            } else {
                tx.query_row(
                    "SELECT coalesce(max(last), 0) FROM streams WHERE name = ?1",
                    [stream],
                    |row| row.get(0),
                )
            }
            .map_err(told)?;
            tx.execute(
                "INSERT INTO follows (follower, stream, owner, seen, start, at)
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
                params![follower, stream, owner, seen, now],
            )
            .map_err(told)?;
            Ok(Place {
                seen,
                ..Place::default()
            })
        })
    }

    /// Forgets the place; whether there was one.
    pub(crate) fn unfollow(&mut self, follower: &str, stream: &str) -> Result<bool, String> {
        self.0
            .execute("DELETE FROM follows WHERE follower = ?1 AND stream = ?2", [
                follower, stream,
            ])
            .map(|gone| gone > 0)
            .map_err(told)
    }

    /// Handled up to `seq`. One acknowledged before stays so.
    pub(crate) fn ack(&mut self, follower: &str, stream: &str, seq: i64) -> Result<(), String> {
        self.change(|tx| {
            let Some(place) = place(tx, follower, stream)? else {
                return Err(format!("you do not follow `{stream}`"));
            };
            if seq <= place.seen {
                return Ok(());
            }
            // Past what it was told it would skip events it never heard.
            if seq > place.tried {
                return Err(format!("event {seq} of `{stream}` has not come to you yet"));
            }
            tx.execute(
                "UPDATE follows SET seen = ?3, attempts = 0, due = 0
                 WHERE follower = ?1 AND stream = ?2",
                params![follower, stream, seq],
            )
            .map_err(told)?;
            Ok(())
        })
    }

    /// What `follower` is to hear of `stream` now. An event told is claimed
    /// first, so its attempt counts even if telling it ends the app.
    pub(crate) fn next(&mut self, follower: &str, stream: &str, now: i64) -> Result<Next, String> {
        self.change(|tx| {
            let Some(place) = place(tx, follower, stream)? else {
                return Ok(Next::Nothing);
            };
            let Some((event, _)) = event(
                tx,
                "WHERE e.stream = ?1 AND e.seq > ?2 ORDER BY e.seq LIMIT 1",
                params![stream, place.seen],
            )?
            else {
                return Ok(Next::Nothing);
            };
            let attempts = if place.tried == event.seq {
                place.attempts
            } else {
                0
            };
            // A clock set back must not hold it for longer than it ever waits.
            if attempts > 0 && place.due > now && place.due <= now + LONGEST_WAIT {
                return Ok(Next::Wait(place.due));
            }
            if attempts >= MAX_ATTEMPTS {
                tx.execute(
                    "UPDATE follows SET seen = ?3, attempts = 0, due = 0, aside = aside + 1
                     WHERE follower = ?1 AND stream = ?2",
                    params![follower, stream, event.seq],
                )
                .map_err(told)?;
                return Ok(Next::Aside {
                    seq: event.seq,
                    aside: place.aside + 1,
                });
            }
            let due = now + wait(attempts + 1);
            tx.execute(
                "UPDATE follows SET tried = ?3, attempts = ?4, due = ?5, at = ?6
                 WHERE follower = ?1 AND stream = ?2",
                params![follower, stream, event.seq, attempts + 1, due, now],
            )
            .map_err(told)?;
            Ok(Next::Tell {
                missed: event.seq - place.seen - 1,
                attempt: attempts + 1,
                aside: place.aside,
                due,
                event,
            })
        })
    }

    /// The event `seq` never reached its follower, whose window or mod was
    /// gone: that was no attempt.
    pub(crate) fn unheard(&mut self, follower: &str, stream: &str, seq: i64) -> Result<(), String> {
        self.0
            .execute(
                "UPDATE follows SET attempts = max(attempts - 1, 0), due = 0
                 WHERE follower = ?1 AND stream = ?2 AND tried = ?3 AND seen < ?3",
                params![follower, stream, seq],
            )
            .map(drop)
            .map_err(told)
    }

    /// The newest event of `stream`, with the package it came from.
    pub(crate) fn latest(&self, stream: &str) -> Result<Option<(Event, String)>, String> {
        event(
            &self.0,
            "WHERE e.stream = ?1 ORDER BY e.seq DESC LIMIT 1",
            params![stream],
        )
    }

    /// Every stream, with the package its newest event came from.
    pub(crate) fn streams(&self) -> Result<BTreeMap<String, String>, String> {
        self.0
            .prepare("SELECT name, package FROM streams")
            .and_then(|mut all| {
                all.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect()
            })
            .map_err(told)
    }
}

/// Turns on the write-ahead log. SQLite does not wait here for another copy of
/// the app doing the same to a new file: it fails at once, whatever the timeout.
fn wal(db: &Connection) -> rusqlite::Result<()> {
    let end = Instant::now() + BUSY;
    loop {
        match db.pragma_update(None, "journal_mode", "WAL") {
            Err(error)
                if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && Instant::now() < end =>
            {
                std::thread::sleep(Duration::from_millis(10));
            },
            done => return done,
        }
    }
}

/// Seconds until the event told for the `attempt`th time comes again.
fn wait(attempt: i64) -> i64 {
    FIRST_WAIT
        .saturating_mul(1 << (attempt - 1).clamp(0, 16))
        .min(LONGEST_WAIT)
}

fn place(db: &Connection, follower: &str, stream: &str) -> Result<Option<Place>, String> {
    db.query_row(
        "SELECT seen, tried, attempts, due, aside FROM follows
         WHERE follower = ?1 AND stream = ?2",
        [follower, stream],
        |row| {
            Ok(Place {
                seen: row.get(0)?,
                tried: row.get(1)?,
                attempts: row.get(2)?,
                due: row.get(3)?,
                aside: row.get(4)?,
            })
        },
    )
    .optional()
    .map_err(told)
}

/// The event `which` names, with the package its stream's newest came from.
fn event(
    db: &Connection,
    which: &str,
    params: impl rusqlite::Params,
) -> Result<Option<(Event, String)>, String> {
    let sql = format!(
        "SELECT e.stream, e.seq, s.owner, e.at, e.data, s.package
         FROM events e JOIN streams s ON s.name = e.stream {which}"
    );
    let found: Option<(Event, String, String)> = db
        .prepare_cached(&sql)
        .and_then(|mut one| {
            one.query_row(params, |row| {
                Ok((
                    Event {
                        stream: row.get(0)?,
                        seq: row.get(1)?,
                        by: row.get(2)?,
                        at: row.get(3)?,
                        data: serde_json::Value::Null,
                    },
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .optional()
        })
        .map_err(told)?;
    found
        .map(|(event, data, package)| {
            let data = serde_json::from_str(&data).map_err(|error| error.to_string())?;
            Ok((Event { data, ..event }, package))
        })
        .transpose()
}

/// Notes that `owner` comes from `package`. When it came from another one
/// before, that one's events and keys are not the new one's: they go, and the
/// numbers go on, so who follows is told what it missed.
fn settle(tx: &Transaction<'_>, owner: &str, package: &str) -> Result<(), String> {
    let before: Option<String> = tx
        .query_row("SELECT package FROM mods WHERE name = ?1", [owner], |row| {
            row.get(0)
        })
        .optional()
        .map_err(told)?;
    if before.as_deref() == Some(package) {
        return Ok(());
    }
    if before.is_some() {
        for sql in [
            "DELETE FROM events WHERE stream IN (SELECT name FROM streams WHERE owner = ?1)",
            "DELETE FROM keys WHERE stream IN (SELECT name FROM streams WHERE owner = ?1)",
            "UPDATE streams SET bytes = 0 WHERE owner = ?1",
        ] {
            tx.execute(sql, [owner]).map_err(told)?;
        }
    }
    tx.execute(
        "INSERT INTO mods (name, package) VALUES (?1, ?2)
         ON CONFLICT (name) DO UPDATE SET package = ?2",
        [owner, package],
    )
    .map_err(told)?;
    Ok(())
}

/// Sees that `by` may have `stream` beside those its mod and its plugin have.
fn room(tx: &Transaction<'_>, by: Publisher<'_>, stream: &str, now: i64) -> Result<(), String> {
    let (owner, package): (String, String) = tx
        .query_row(
            "SELECT owner, package FROM streams WHERE name = ?1",
            [stream],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(told)?
        .unwrap_or_default();
    for (column, whose, had, most) in [
        ("owner", by.owner, owner, MAX_STREAMS),
        ("package", by.package, package, limits::MAX_THEIRS),
    ] {
        // No package: a mod of the app's or the user's own. One that takes the
        // stream of another needs the room for it as for a new one.
        if whose.is_empty() || whose == had {
            continue;
        }
        let count: i64 = tx
            .query_row(
                &format!("SELECT count(*) FROM streams WHERE {column} = ?1"),
                [whose],
                |row| row.get(0),
            )
            .map_err(told)?;
        if count < most {
            continue;
        }
        // One nobody follows, as its numbers start over if it comes back.
        let unused: Option<String> = tx
            .query_row(
                &format!(
                    "SELECT name FROM streams WHERE {column} = ?1 AND at < ?2
                        AND name NOT IN (SELECT stream FROM follows) ORDER BY at LIMIT 1"
                ),
                params![whose, now - MAX_AGE],
                |row| row.get(0),
            )
            .optional()
            .map_err(told)?;
        let Some(unused) = unused else {
            return Err(format!(
                "`{whose}` has {most} streams, the most there can be"
            ));
        };
        limits::drop_stream(tx, &unused)?;
    }
    Ok(())
}

/// Lets go of what `stream` keeps no longer, now that `last` is its newest.
fn trim(tx: &Transaction<'_>, stream: &str, last: i64, now: i64) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM keys WHERE stream = ?1 AND (seq <= ?2 OR at < ?3)",
        params![stream, last - MAX_KEYS, now - KEY_AGE],
    )?;
    let mut freed = 0;
    {
        let mut gone = tx.prepare_cached(
            "DELETE FROM events WHERE stream = ?1 AND seq < ?2 AND (seq <= ?3 OR at < ?4)
             RETURNING length(CAST(data AS BLOB))",
        )?;
        let sizes = gone.query_map(
            params![stream, last, last - MAX_EVENTS, now - MAX_AGE],
            |row| row.get::<_, i64>(0),
        )?;
        for size in sizes {
            freed += size?;
        }
    }
    let bytes: i64 = tx.query_row(
        "UPDATE streams SET bytes = bytes - ?2 WHERE name = ?1 RETURNING bytes",
        params![stream, freed],
        |row| row.get(0),
    )?;
    if bytes <= MAX_BYTES {
        return Ok(());
    }
    // Too much data: the oldest go until the rest fits.
    let mut left = bytes;
    let mut upto = 0;
    {
        let mut oldest = tx.prepare_cached(
            "SELECT seq, length(CAST(data AS BLOB)) FROM events
             WHERE stream = ?1 AND seq < ?2 ORDER BY seq",
        )?;
        let mut rows = oldest.query(params![stream, last])?;
        while left > MAX_BYTES {
            let Some(row) = rows.next()? else {
                break;
            };
            upto = row.get(0)?;
            left -= row.get::<_, i64>(1)?;
        }
    }
    tx.execute(
        "DELETE FROM events WHERE stream = ?1 AND seq <= ?2",
        params![stream, upto],
    )?;
    tx.execute("UPDATE streams SET bytes = ?2 WHERE name = ?1", params![
        stream, left
    ])?;
    Ok(())
}

/// Events are what plugins say of the user: only they may read them.
#[cfg(unix)]
fn private(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?
        .set_permissions(std::fs::Permissions::from_mode(0o600))
}

/// The user's own folder keeps it from others there.
#[cfg(not(unix))]
#[expect(clippy::unnecessary_wraps, reason = "as on Unix")]
fn private(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

fn told(error: rusqlite::Error) -> String {
    format!("cannot keep the events: {error}")
}

#[path = "store/limits.rs"]
mod limits;
#[path = "store/log.rs"]
mod log;
pub(crate) use log::Query;

#[cfg(test)]
#[path = "store/tests.rs"]
mod tests;
