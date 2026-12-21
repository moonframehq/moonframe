//! What happened to each torrent: added, started, stopped (and why),
//! completed, moved, tracker errors, held by the VPN guard. Read from the
//! changes `sync/maindata` brings, so it works on either engine, and kept
//! in the server's statistics file (`stats-<server>.sqlite3`, a table of
//! its own) so it outlives a restart.

use {
    crate::{
        model::{Activity, Torrent},
        sync::Maindata,
    },
    rusqlite::{Connection, params},
    serde_json::{Map, Value, json},
    std::{
        collections::BTreeMap,
        path::Path,
        time::{Duration, Instant},
    },
};

/// How many entries the Journal tab shows, newest first, and how many are
/// kept of each torrent.
const SHOWN: i64 = 200;

/// Entries older than this (seconds) are dropped, so a server whose
/// torrents come and go does not grow the file forever.
const KEPT_FOR: i64 = 180 * 24 * 60 * 60;

/// How often (seconds) old entries are pruned while the journal writes.
const PRUNE_EVERY: i64 = 60 * 60;

/// How long a reason given for a stop holds: a stop that never comes
/// (the request failed) must not explain a later, unrelated one.
const REASON_HOLDS: Duration = Duration::from_secs(60);

/// How long to wait before opening a statistics file that failed again.
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// What a torrent was, last seen, to tell what changed.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    version: u64,
    stopped: bool,
    complete: bool,
    error: bool,
    tracker_error: bool,
    save_path: String,
}

impl Seen {
    /// Whether `fields` say the same as this, but for the version: read
    /// without building the whole torrent, as most changes are speeds.
    fn same(&self, fields: &Map<String, Value>) -> bool {
        let torrent = Torrent {
            state: fields
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            ..Torrent::default()
        };
        let activity = torrent.activity();
        let flag = |key: &str| fields.get(key).and_then(Value::as_bool).unwrap_or(false);
        let private = fields.get("private").and_then(Value::as_bool) == Some(true);
        self.stopped == (activity == Activity::Stopped)
            && self.error == (activity == Activity::Error)
            && self.complete
                == (fields
                    .get("progress")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
                    >= 1.0)
            && self.tracker_error
                == (flag("has_tracker_error") || (private && flag("has_other_announce_error")))
            && fields
                .get("save_path")
                .and_then(Value::as_str)
                .unwrap_or("")
                == self.save_path
    }

    fn of(torrent: &Torrent, version: u64) -> Self {
        let activity = torrent.activity();
        Self {
            version,
            stopped: activity == Activity::Stopped,
            complete: torrent.progress >= 1.0,
            error: activity == Activity::Error,
            tracker_error: torrent.tracker_error,
            save_path: torrent.save_path.clone(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Journal {
    db: Option<Connection>,
    /// The server whose file is open (or was tried), so a switch opens
    /// that server's own.
    server: String,
    /// When opening the file failed, so it is tried again after a while.
    failed: Option<Instant>,
    /// When old entries were last pruned (Unix seconds); 0 before the first.
    pruned: i64,
    seen: BTreeMap<String, Seen>,
    /// Whether the torrents there at the start were taken in, so they are
    /// not all logged as added.
    baseline: bool,
    /// Why a torrent about to stop is stopped, said by what stops it, and
    /// when: a reason older than `REASON_HOLDS` is dropped.
    reasons: BTreeMap<String, (&'static str, Instant)>,
    /// The sync's revision last taken in: nothing to look at until it
    /// moves.
    revision: u64,
    /// The newest torrent version taken in. Versions come from one counter
    /// that only grows, so a torrent whose version is above it changed
    /// since: the others are not looked at.
    newest: u64,
}

impl Journal {
    /// Use the statistics file of the server at `url`, opened once; a
    /// failure leaves the journal off, says so in the log, and is tried
    /// again after `RETRY_AFTER`.
    pub(crate) fn open(&mut self, url: &str) {
        if self.server == url {
            let retry = self.failed.is_some_and(|at| at.elapsed() >= RETRY_AFTER);
            if !retry {
                return;
            }
        } else {
            self.server = url.to_owned();
            self.seen.clear();
            self.reasons.clear();
            self.baseline = false;
            self.newest = 0;
            self.pruned = 0;
        }
        let path = crate::vpn::file()
            .with_file_name(format!("stats-{}.sqlite3", crate::profiles::id(url)));
        self.db = match Self::connect(&path) {
            Ok(db) => {
                self.failed = None;
                Some(db)
            },
            Err(e) => {
                tracing::warn!("torrent journal: {e}");
                self.failed = Some(Instant::now());
                None
            },
        };
    }

    fn connect(path: &Path) -> rusqlite::Result<Connection> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_millis(500))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS journal (
                hash TEXT NOT NULL, at INTEGER NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS journal_hash ON journal (hash, at);",
        )?;
        Ok(db)
    }

    /// A journal in memory, standing for the server at `url`'s.
    #[cfg(test)]
    pub(crate) fn in_memory(url: &str) -> Self {
        Self {
            db: Connection::open_in_memory()
                .and_then(|db| {
                    db.execute_batch(
                        "CREATE TABLE journal (hash TEXT, at INTEGER, kind TEXT, text TEXT);",
                    )?;
                    Ok(db)
                })
                .ok(),
            server: url.to_owned(),
            ..Self::default()
        }
    }

    /// Say why these torrents are about to stop: the next stop of each is
    /// logged with it.
    pub(crate) fn because(&mut self, hashes: &[String], reason: &'static str) {
        let now = Instant::now();
        for hash in hashes {
            self.reasons.insert(hash.clone(), (reason, now));
        }
    }

    /// Take in what the last sync changed. Only torrents whose fields
    /// changed are looked at. `held`: the VPN guard holds torrents stopped.
    pub(crate) fn observe(&mut self, data: &Maindata, held: bool, now: i64) {
        if self.db.is_none() || (self.baseline && data.revision == self.revision) {
            return;
        }
        self.revision = data.revision;
        self.reasons
            .retain(|_, (_, at)| at.elapsed() < REASON_HOLDS);
        let mut events: Vec<(String, &'static str, String)> = Vec::new();
        let mut added = false;
        let newest = self.newest;
        for (hash, version) in &data.versions {
            let version = version.fields;
            self.newest = self.newest.max(version);
            if version <= newest && self.baseline {
                continue;
            }
            let Some(fields) = data.torrents.get(hash) else {
                continue;
            };
            let before = self.seen.get_mut(hash);
            match before {
                Some(seen) if seen.version == version => continue,
                Some(seen) if seen.same(fields) => {
                    seen.version = version;
                    continue;
                },
                None => added = true,
                Some(_) => {},
            }
            let before = self.seen.get(hash);
            let torrent = Torrent::from_qbittorrent(hash, fields);
            let now_seen = Seen::of(&torrent, version);
            match before {
                None if self.baseline => {
                    events.push((
                        hash.clone(),
                        "added",
                        format!("Added to {}", torrent.save_path),
                    ));
                    if now_seen.complete {
                        events.push((hash.clone(), "completed", "Already complete".to_owned()));
                    }
                },
                None => {},
                Some(was) => {
                    let reason = self.reasons.get(hash).map(|(reason, _)| *reason);
                    changes(was, &now_seen, &torrent, held, reason, |kind, text| {
                        events.push((hash.clone(), kind, text));
                    });
                    if was.stopped != now_seen.stopped && now_seen.stopped {
                        self.reasons.remove(hash);
                    }
                },
            }
            self.seen.insert(hash.clone(), now_seen);
        }
        // Same count and none new: none gone.
        let gone: Vec<String> = if added || self.seen.len() != data.torrents.len() {
            self.seen
                .keys()
                .filter(|hash| !data.torrents.contains_key(*hash))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        for hash in gone {
            self.seen.remove(&hash);
            self.reasons.remove(&hash);
            events.push((hash, "removed", "Removed".to_owned()));
        }
        // An empty first answer (not connected yet) is no baseline.
        self.baseline |= !data.torrents.is_empty() || data.rid > 0;
        self.write(&events, now);
    }

    fn write(&mut self, events: &[(String, &'static str, String)], now: i64) {
        let Some(db) = &mut self.db else {
            return;
        };
        if now - self.pruned >= PRUNE_EVERY {
            self.pruned = now;
            if let Err(e) = prune(db, now) {
                tracing::warn!("torrent journal: {e}");
            }
        }
        if events.is_empty() {
            return;
        }
        let result = (|| -> rusqlite::Result<()> {
            let tx = db.transaction()?;
            {
                let mut insert = tx.prepare_cached(
                    "INSERT INTO journal (hash, at, kind, text) VALUES (?1, ?2, ?3, ?4)",
                )?;
                for (hash, kind, text) in events {
                    insert.execute(params![hash, now, kind, text])?;
                }
            }
            tx.commit()
        })();
        if let Err(e) = result {
            tracing::warn!("torrent journal: {e}");
        }
    }

    /// The Journal tab of `hash`: `{ id, at (Unix seconds), ago, kind,
    /// icon, tone, text }`, newest first.
    pub(crate) fn read(&self, hash: &str, now: i64) -> Value {
        let Some(db) = &self.db else {
            return Value::Array(Vec::new());
        };
        let rows = (|| -> rusqlite::Result<Vec<Value>> {
            let mut query = db.prepare_cached(
                "SELECT rowid, at, kind, text FROM journal WHERE hash = ?1
                 ORDER BY at DESC, rowid DESC LIMIT ?2",
            )?;
            let rows = query.query_map(params![hash, SHOWN], |row| {
                let at: i64 = row.get(1)?;
                let kind: String = row.get(2)?;
                let (icon, tone) = look(&kind);
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "at": at,
                    "ago": crate::format::ago(at, now),
                    "kind": kind,
                    "icon": icon,
                    "tone": tone,
                    "text": row.get::<_, String>(3)?,
                }))
            })?;
            rows.collect()
        })();
        Value::Array(rows.unwrap_or_else(|e| {
            tracing::warn!("torrent journal: {e}");
            Vec::new()
        }))
    }
}

/// Drop entries older than `KEPT_FOR`, and all but the newest `SHOWN` of
/// each torrent, so the file stays bounded.
fn prune(db: &Connection, now: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM journal WHERE at < ?1", params![now - KEPT_FOR])?;
    db.execute(
        "DELETE FROM journal WHERE rowid IN (
            SELECT rowid FROM (
                SELECT rowid, ROW_NUMBER() OVER (
                    PARTITION BY hash ORDER BY at DESC, rowid DESC) AS n
                FROM journal)
            WHERE n > ?1)",
        params![SHOWN],
    )?;
    Ok(())
}

/// What changed between two sightings of a torrent, as `(kind, text)`.
fn changes(
    was: &Seen,
    now: &Seen,
    torrent: &Torrent,
    held: bool,
    reason: Option<&'static str>,
    mut say: impl FnMut(&'static str, String),
) {
    if !was.stopped && now.stopped {
        let text = match reason {
            Some(reason) => reason.to_owned(),
            None if held => "Stopped: the VPN guard holds every torrent".to_owned(),
            None => "Stopped".to_owned(),
        };
        say(
            if held && reason.is_none() {
                "held"
            } else {
                "stopped"
            },
            text,
        );
    } else if was.stopped && !now.stopped {
        say("started", "Started".to_owned());
    }
    if !was.complete && now.complete {
        say("completed", "Completed".to_owned());
    }
    if was.save_path != now.save_path && !now.save_path.is_empty() {
        say("moved", format!("Moved to {}", now.save_path));
    }
    if !was.error && now.error {
        let text = if torrent.state == "missingFiles" {
            "Its files are missing"
        } else {
            "The engine reported an error"
        };
        say("error", text.to_owned());
    }
    if !was.tracker_error && now.tracker_error {
        say("tracker", "A tracker answered with an error".to_owned());
    } else if was.tracker_error && !now.tracker_error {
        say("tracker_ok", "Trackers answer again".to_owned());
    }
}

/// The icon and tone an entry of `kind` shows with.
fn look(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "added" => ("plus", "accent"),
        "started" => ("play", "success"),
        "stopped" => ("square", "muted"),
        "held" => ("shield-alert", "warning"),
        "completed" => ("circle-check", "success"),
        "moved" => ("folder-input", "accent"),
        "error" | "tracker" => ("triangle-alert", "danger"),
        "tracker_ok" => ("radio-tower", "success"),
        "removed" => ("trash-2", "muted"),
        _ => ("dot", "muted"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod prune_tests {
    use super::*;

    #[test]
    fn prune_keeps_the_newest_of_each_torrent_and_drops_old_ones() {
        let journal = Journal::in_memory("http://localhost:8080");
        let db = journal.db.as_ref().unwrap();
        let now = KEPT_FOR * 2;
        for at in 0..(SHOWN + 50) {
            db.execute(
                "INSERT INTO journal VALUES ('a', ?1, 'started', 'Started')",
                params![now - at],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO journal VALUES ('b', ?1, 'added', 'Added')",
            params![now - KEPT_FOR - 1],
        )
        .unwrap();
        db.execute(
            "INSERT INTO journal VALUES ('c', ?1, 'added', 'Added')",
            params![now],
        )
        .unwrap();
        prune(db, now).unwrap();
        let count = |hash: &str| -> i64 {
            db.query_row(
                "SELECT COUNT(*) FROM journal WHERE hash = ?1",
                params![hash],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(count("a"), SHOWN);
        assert_eq!(count("b"), 0);
        assert_eq!(count("c"), 1);
        let oldest: i64 = db
            .query_row("SELECT MIN(at) FROM journal WHERE hash = 'a'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(oldest, now - SHOWN + 1);
    }
}
