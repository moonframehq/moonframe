//! The statistics database, one SQLite file per server. Traffic is kept in
//! buckets that grow as they age: every sample lands in each tier at once,
//! and each tier keeps only its span, so nothing rolls up later and the
//! file stays bounded. The server's totals keep 10 s for two hours, a
//! minute for two days, an hour for 90 days and a day for ever; each
//! torrent's share keeps one tier per graph period (10 s, 10 minutes, an
//! hour, four hours) for that period and a little more, and a day for
//! ever. Torrents keep their name after they are removed, so old records
//! still read.
//!
//! What the worker has not written yet stays in [`Pending`]; a query reads
//! both, so the last minute shows before it is written.

use {
    super::sample::{Moved, Sample},
    rusqlite::{Connection, OptionalExtension, params},
    std::{
        collections::{BTreeMap, HashMap},
        path::Path,
    },
};

/// The server's tiers: each bucket in seconds and how long it is kept
/// (`None`: for ever). The two finest outlive their period so that a
/// period can be compared with the one before it.
pub(crate) const TOTALS: [(i64, Option<i64>); 4] = [
    (10, Some(2 * 3600)),
    // Two days and an hour: the Day graph compares with the day before.
    (60, Some(2 * 86_400 + 3600)),
    (3600, Some(90 * 86_400)),
    (86_400, None),
];

/// Each torrent's tiers: one a graph period reads (its point), kept for
/// that period, and a day kept for ever.
pub(crate) const TRAFFIC: [(i64, Option<i64>); 5] = [
    (10, Some(2400)),
    (600, Some(26 * 3600)),
    (3600, Some(8 * 86_400)),
    (4 * 3600, Some(31 * 86_400)),
    (86_400, None),
];

/// Where a bucket starts: hours and days start on the local clock, so a
/// day is a day where the user is (`offset`, seconds east of UTC).
pub(crate) fn bucket(tier: i64, at: i64, offset: i64) -> i64 {
    (at + offset).div_euclid(tier) * tier - offset
}

/// One bucket of all the server's traffic: bytes moved, and the seconds
/// recorded in it, while torrents ran (`covered`) or while the VPN guard
/// held them (`held`). A bucket with neither is a gap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cell {
    pub down: i64,
    pub up: i64,
    pub covered: i64,
    pub held: i64,
}

impl Cell {
    pub(crate) fn add(&mut self, other: &Self) {
        self.down += other.down;
        self.up += other.up;
        self.covered += other.covered;
        self.held += other.held;
    }
}

/// What the top lists group by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    Torrent,
    Tracker,
    Category,
}

/// A torrent's traffic row: tier, start, hash, category, tracker.
pub(crate) type Key = (i64, i64, String, String, String);

/// The first key of `tier` at or after `start`, for ranges over
/// [`Pending::traffic`].
pub(crate) fn first(tier: i64, start: i64) -> Key {
    (tier, start, String::new(), String::new(), String::new())
}

/// Samples taken in but not yet written.
#[derive(Default)]
pub(crate) struct Pending {
    pub totals: BTreeMap<(i64, i64), Cell>,
    /// (tier, start, hash, category, tracker) to the torrent's traffic
    /// in that bucket under that category and tracker: a torrent moved to
    /// another category keeps what it moved before under the old one.
    pub traffic: BTreeMap<Key, Moved>,
}

impl Pending {
    pub(crate) fn add(&mut self, sample: &Sample, offset: i64) {
        let (down, up) = sample
            .moved
            .iter()
            .fold((0, 0), |(d, u), m| (d + m.down, u + m.up));
        let cell = Cell {
            down,
            up,
            covered: if sample.held {
                0
            } else {
                sample.seconds
            },
            held: if sample.held {
                sample.seconds
            } else {
                0
            },
        };
        for (tier, _) in TOTALS {
            let start = bucket(tier, sample.at, offset);
            self.totals.entry((tier, start)).or_default().add(&cell);
        }
        for (tier, _) in TRAFFIC {
            let start = bucket(tier, sample.at, offset);
            for moved in &sample.moved {
                let key = (
                    tier,
                    start,
                    moved.hash.clone(),
                    moved.category.clone(),
                    moved.tracker.clone(),
                );
                let entry = self.traffic.entry(key).or_insert_with(|| Moved {
                    down: 0,
                    up: 0,
                    ..moved.clone()
                });
                entry.name.clone_from(&moved.name);
                entry.down += moved.down;
                entry.up += moved.up;
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.totals.is_empty()
    }
}

pub(crate) struct Store {
    db: Connection,
    /// Hash to its row id, and (kind, name) to a name's id.
    torrents: HashMap<String, i64>,
    names: HashMap<(i64, String), i64>,
}

/// The schema's version (`PRAGMA user_version`). A file from before it
/// (traffic keyed without its category and tracker) starts again.
const VERSION: i64 = 1;

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
CREATE TABLE IF NOT EXISTS torrents (
    id INTEGER PRIMARY KEY, hash TEXT NOT NULL UNIQUE, name TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS names (
    id INTEGER PRIMARY KEY, kind INTEGER NOT NULL, name TEXT NOT NULL, UNIQUE (kind, name));
CREATE TABLE IF NOT EXISTS totals (
    tier INTEGER NOT NULL, start INTEGER NOT NULL,
    down INTEGER NOT NULL, up INTEGER NOT NULL,
    covered INTEGER NOT NULL, held INTEGER NOT NULL,
    PRIMARY KEY (tier, start)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS traffic (
    tier INTEGER NOT NULL, start INTEGER NOT NULL, torrent INTEGER NOT NULL,
    category INTEGER NOT NULL, tracker INTEGER NOT NULL,
    down INTEGER NOT NULL, up INTEGER NOT NULL,
    PRIMARY KEY (tier, start, torrent, category, tracker)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS traffic_by_torrent ON traffic (torrent, tier, start);
";

/// `names.kind` of a category and of a tracker.
const CATEGORY: i64 = 0;
const TRACKER: i64 = 1;

impl Store {
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        // What the user moved is theirs alone, like the crate's other state
        // files; SQLite gives its journal the database's mode.
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .mode(0o600)
                .open(path)
                .and_then(|file| file.set_permissions(std::fs::Permissions::from_mode(0o600)))
                .map_err(|e| e.to_string())?;
        }
        Self::with(Connection::open(path).map_err(|e| e.to_string())?)
    }

    #[cfg(test)]
    #[allow(clippy::expect_used)]
    pub(crate) fn memory() -> Self {
        Self::with(Connection::open_in_memory().expect("in-memory database"))
            .expect("statistics schema")
    }

    fn with(db: Connection) -> Result<Self, String> {
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        if version < VERSION {
            db.execute_batch("DROP TABLE IF EXISTS traffic; DROP TABLE IF EXISTS totals;")
                .map_err(|e| e.to_string())?;
        }
        db.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        db.execute_batch(&format!("PRAGMA user_version = {VERSION}"))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            db,
            torrents: HashMap::new(),
            names: HashMap::new(),
        })
    }

    /// Write what is pending in one transaction and drop what each tier
    /// no longer keeps. When it fails, the ids learned in it are forgotten:
    /// the rollback took their rows away, and a retry must not use them.
    pub(crate) fn write(&mut self, pending: &Pending, now: i64) -> rusqlite::Result<()> {
        let written = self.write_once(pending, now);
        if written.is_err() {
            self.torrents.clear();
            self.names.clear();
        }
        written
    }

    fn write_once(&mut self, pending: &Pending, now: i64) -> rusqlite::Result<()> {
        let tx = self.db.transaction()?;
        {
            let mut totals = tx.prepare_cached(
                "INSERT INTO totals VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (tier, start) DO UPDATE SET down = down + excluded.down,
                 up = up + excluded.up, covered = covered + excluded.covered,
                 held = held + excluded.held",
            )?;
            for ((tier, start), cell) in &pending.totals {
                totals.execute(params![
                    tier,
                    start,
                    cell.down,
                    cell.up,
                    cell.covered,
                    cell.held
                ])?;
            }
            let mut traffic = tx.prepare_cached(
                "INSERT INTO traffic VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (tier, start, torrent, category, tracker) DO UPDATE SET
                 down = down + excluded.down, up = up + excluded.up",
            )?;
            for ((tier, start, hash, ..), moved) in &pending.traffic {
                let torrent = torrent_id(&tx, &mut self.torrents, hash, &moved.name)?;
                let category = name_id(&tx, &mut self.names, CATEGORY, &moved.category)?;
                let tracker = name_id(&tx, &mut self.names, TRACKER, &moved.tracker)?;
                traffic.execute(params![
                    tier, start, torrent, category, tracker, moved.down, moved.up
                ])?;
            }
            for (table, tiers) in [("totals", &TOTALS[..]), ("traffic", &TRAFFIC[..])] {
                let sql = format!("DELETE FROM {table} WHERE tier = ?1 AND start < ?2");
                for (tier, keep) in tiers {
                    if let Some(keep) = keep {
                        tx.execute(&sql, params![tier, now - keep])?;
                    }
                }
            }
        }
        tx.commit()
    }

    /// The server's buckets of one tier from `from` up to `to`, by start.
    pub(crate) fn totals(&self, tier: i64, from: i64, to: i64) -> BTreeMap<i64, Cell> {
        let mut out = BTreeMap::new();
        let mut read = || -> rusqlite::Result<()> {
            let mut query = self.db.prepare_cached(
                "SELECT start, down, up, covered, held FROM totals
                 WHERE tier = ?1 AND start >= ?2 AND start < ?3",
            )?;
            let rows = query.query_map(params![tier, from, to], |row| {
                Ok((row.get(0)?, Cell {
                    down: row.get(1)?,
                    up: row.get(2)?,
                    covered: row.get(3)?,
                    held: row.get(4)?,
                }))
            })?;
            for row in rows {
                let (start, cell) = row?;
                out.insert(start, cell);
            }
            Ok(())
        };
        if let Err(error) = read() {
            tracing::warn!("statistics: {error}");
        }
        out
    }

    /// One torrent's buckets of one tier, as (down, up) by start, whatever
    /// it was counted under.
    pub(crate) fn torrent(&self, tier: i64, from: i64, to: i64, hash: &str) -> BTreeMap<i64, Cell> {
        let mut out = BTreeMap::new();
        let mut read = || -> rusqlite::Result<()> {
            let mut query = self.db.prepare_cached(
                "SELECT t.start, SUM(t.down), SUM(t.up) FROM traffic t
                 JOIN torrents n ON n.id = t.torrent
                 WHERE n.hash = ?4 AND t.tier = ?1 AND t.start >= ?2 AND t.start < ?3
                 GROUP BY t.start",
            )?;
            let rows = query.query_map(params![tier, from, to, hash], |row| {
                Ok((row.get(0)?, Cell {
                    down: row.get(1)?,
                    up: row.get(2)?,
                    ..Cell::default()
                }))
            })?;
            for row in rows {
                let (start, cell) = row?;
                out.insert(start, cell);
            }
            Ok(())
        };
        if let Err(error) = read() {
            tracing::warn!("statistics: {error}");
        }
        out
    }

    /// What each torrent moved from `from` up to `to`, under each
    /// category and tracker it was counted in: one pass over the tier.
    pub(crate) fn moved(&self, tier: i64, from: i64, to: i64) -> Vec<Moved> {
        let mut out = Vec::new();
        let mut read = || -> rusqlite::Result<()> {
            let mut query = self.db.prepare_cached(
                "SELECT n.hash, n.name, c.name, k.name, s.down, s.up FROM (
                     SELECT torrent, category, tracker, SUM(down) AS down, SUM(up) AS up
                     FROM traffic WHERE tier = ?1 AND start >= ?2 AND start < ?3
                     GROUP BY torrent, category, tracker) s
                 JOIN torrents n ON n.id = s.torrent
                 JOIN names c ON c.id = s.category
                 JOIN names k ON k.id = s.tracker",
            )?;
            let rows = query.query_map(params![tier, from, to], |row| {
                Ok(Moved {
                    hash: row.get(0)?,
                    name: row.get(1)?,
                    category: row.get(2)?,
                    tracker: row.get(3)?,
                    down: row.get(4)?,
                    up: row.get(5)?,
                })
            })?;
            for row in rows {
                out.push(row?);
            }
            Ok(())
        };
        if let Err(error) = read() {
            tracing::warn!("statistics: {error}");
        }
        out
    }

    /// How many rows the database holds, for the tests and the benchmark.
    #[cfg(test)]
    pub(crate) fn rows(&self) -> (i64, i64) {
        let count = |table: &str| {
            self.db
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap_or(0)
        };
        (count("totals"), count("traffic"))
    }
}

fn torrent_id(
    tx: &rusqlite::Transaction<'_>,
    cache: &mut HashMap<String, i64>,
    hash: &str,
    name: &str,
) -> rusqlite::Result<i64> {
    if let Some(id) = cache.get(hash) {
        return Ok(*id);
    }
    tx.execute(
        "INSERT INTO torrents (hash, name) VALUES (?1, ?2)
         ON CONFLICT (hash) DO UPDATE SET name = excluded.name WHERE excluded.name != ''",
        params![hash, name],
    )?;
    let id = tx.query_row("SELECT id FROM torrents WHERE hash = ?1", [hash], |row| {
        row.get(0)
    })?;
    cache.insert(hash.to_owned(), id);
    Ok(id)
}

fn name_id(
    tx: &rusqlite::Transaction<'_>,
    cache: &mut HashMap<(i64, String), i64>,
    kind: i64,
    name: &str,
) -> rusqlite::Result<i64> {
    let key = (kind, name.to_owned());
    if let Some(id) = cache.get(&key) {
        return Ok(*id);
    }
    let found = tx
        .query_row(
            "SELECT id FROM names WHERE kind = ?1 AND name = ?2",
            params![kind, name],
            |row| row.get(0),
        )
        .optional()?;
    let id = match found {
        Some(id) => id,
        None => {
            tx.execute("INSERT INTO names (kind, name) VALUES (?1, ?2)", params![
                kind, name
            ])?;
            tx.last_insert_rowid()
        },
    };
    cache.insert(key, id);
    Ok(id)
}
