//! The index on disk: `index.sqlite` in Mooncast's state folder. Everything
//! is read once, at the start; after that only what changes is written. With
//! no folder, or a file that cannot be used, it is kept in memory alone.

use {
    super::{Found, Uses},
    rusqlite::{Connection, params},
    std::{collections::HashMap, fs, path::Path, time::Duration},
};

/// Raised with each change to the tables; an older one's apps are found again.
const VERSION: i64 = 1;
/// Words remembered with the app they opened.
const PICKS: i64 = 2000;
/// Longer than anyone types to find an app.
const LONGEST: usize = 100;

const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS apps (
        id TEXT PRIMARY KEY, name TEXT NOT NULL, words TEXT NOT NULL,
        program TEXT NOT NULL, picture TEXT NOT NULL, changed INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS uses (
        id TEXT PRIMARY KEY, score REAL NOT NULL, last INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS picks (
        typed TEXT PRIMARY KEY, id TEXT NOT NULL, last INTEGER NOT NULL
    ) WITHOUT ROWID;
";

#[derive(Default)]
pub(super) struct Kept {
    pub(super) apps: Vec<Found>,
    pub(super) uses: HashMap<String, Uses>,
    pub(super) picks: HashMap<String, String>,
}

/// `None` keeps nothing.
pub(super) struct Store(Option<Connection>);

impl Store {
    pub(super) fn nowhere() -> Self {
        Self(None)
    }

    pub(super) fn open(folder: &Path) -> Self {
        let file = folder.join("index.sqlite");
        let opened = connect(folder, &file).or_else(|error| {
            // Not a database, or broken: apps are found again, so it starts
            // anew, and the old file stays to be looked at.
            if !broken(&error) {
                return Err(error);
            }
            tracing::warn!("the index is broken, and starts anew: {error}");
            fs::rename(&file, folder.join("index.broken")).map_err(|_| error)?;
            connect(folder, &file)
        });
        Self(
            opened
                .inspect_err(|error| tracing::warn!("cannot keep the index: {error}"))
                .ok(),
        )
    }

    pub(super) fn load(&self) -> Kept {
        let Some(db) = &self.0 else {
            return Kept::default();
        };
        load(db).unwrap_or_else(|error| {
            tracing::warn!("cannot read the index: {error}");
            Kept::default()
        })
    }

    pub(super) fn update(&mut self, changed: &[Found], gone: &[String]) {
        if changed.is_empty() && gone.is_empty() {
            return;
        }
        self.write(|db| {
            let mut put =
                db.prepare("INSERT OR REPLACE INTO apps VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
            for app in changed {
                put.execute(params![
                    app.id,
                    app.name,
                    app.words.join("\n"),
                    app.program,
                    app.picture,
                    app.changed
                ])?;
            }
            let mut drop = db.prepare("DELETE FROM apps WHERE id = ?1")?;
            for id in gone {
                drop.execute([id])?;
            }
            Ok(())
        });
    }

    pub(super) fn used(&mut self, id: &str, uses: Uses, typed: &str) {
        self.write(|db| {
            db.execute("INSERT OR REPLACE INTO uses VALUES (?1, ?2, ?3)", params![
                id, uses.score, uses.last
            ])?;
            if typed.is_empty() || typed.len() > LONGEST {
                return Ok(());
            }
            db.execute("INSERT OR REPLACE INTO picks VALUES (?1, ?2, ?3)", params![
                typed, id, uses.last
            ])?;
            db.execute(
                "DELETE FROM picks WHERE typed IN \
                 (SELECT typed FROM picks ORDER BY last DESC LIMIT -1 OFFSET ?1)",
                [PICKS],
            )?;
            Ok(())
        });
    }

    fn write(&mut self, act: impl FnOnce(&Connection) -> rusqlite::Result<()>) {
        let Some(db) = &mut self.0 else {
            return;
        };
        let written = db.transaction().and_then(|all| {
            act(&all)?;
            all.commit()
        });
        if let Err(error) = written {
            tracing::warn!("cannot write the index: {error}");
        }
    }
}

fn connect(folder: &Path, file: &Path) -> rusqlite::Result<Connection> {
    // Without it the open below fails, and says why.
    let _ = fs::create_dir_all(folder);
    let db = Connection::open(file)?;
    db.busy_timeout(Duration::from_millis(500))?;
    // Losing the last open to a power cut is fine; waiting for the disk at
    // each is not.
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "NORMAL")?;
    let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version != VERSION {
        db.execute_batch("DROP TABLE IF EXISTS apps")?;
    }
    db.execute_batch(TABLES)?;
    db.pragma_update(None, "user_version", VERSION)?;
    Ok(db)
}

fn broken(error: &rusqlite::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};

    matches!(
        error.sqlite_error_code(),
        Some(DatabaseCorrupt | NotADatabase)
    )
}

fn load(db: &Connection) -> rusqlite::Result<Kept> {
    let apps = db
        .prepare("SELECT id, name, words, program, picture, changed FROM apps")?
        .query_map([], |row| {
            let words: String = row.get(2)?;
            Ok(Found {
                id: row.get(0)?,
                name: row.get(1)?,
                words: words.lines().map(str::to_owned).collect(),
                program: row.get(3)?,
                picture: row.get(4)?,
                changed: row.get(5)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let uses = db
        .prepare("SELECT id, score, last FROM uses")?
        .query_map([], |row| {
            Ok((row.get(0)?, Uses {
                score: row.get(1)?,
                last: row.get(2)?,
            }))
        })?
        .collect::<Result<_, _>>()?;
    let picks = db
        .prepare("SELECT typed, id FROM picks")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(Kept { apps, uses, picks })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn app(id: &str) -> Found {
        Found {
            id: id.to_owned(),
            name: "Notes".to_owned(),
            words: vec!["Écrire".to_owned(), "memo".to_owned()],
            program: "/bin/notes".to_owned(),
            picture: "notes".to_owned(),
            changed: 7,
        }
    }

    #[test]
    fn it_comes_back_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(folder.path());
        store.update(&[app("a"), app("b")], &[]);
        store.update(&[], &["b".to_owned()]);
        let uses = Uses {
            score: 1.5,
            last: 9,
        };
        store.used("a", uses, "no");
        drop(store);

        let kept = Store::open(folder.path()).load();
        assert_eq!(kept.apps, [app("a")]);
        assert_eq!(kept.uses["a"], uses);
        assert_eq!(kept.picks["no"], "a");
    }

    #[test]
    fn a_broken_file_starts_anew() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("index.sqlite"), "not a database, at all").unwrap();
        let mut store = Store::open(folder.path());
        store.update(&[app("a")], &[]);
        assert_eq!(store.load().apps.len(), 1);
        assert!(folder.path().join("index.broken").is_file());
    }

    #[test]
    fn another_versions_apps_are_dropped_but_not_the_uses() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(folder.path());
        store.update(&[app("a")], &[]);
        store.used("a", Uses::default(), "");
        store
            .0
            .as_ref()
            .unwrap()
            .pragma_update(None, "user_version", VERSION + 1)
            .unwrap();
        drop(store);
        let kept = Store::open(folder.path()).load();
        assert!(kept.apps.is_empty());
        assert_eq!(kept.uses.len(), 1);
    }
}
