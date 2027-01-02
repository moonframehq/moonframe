//! SQLite keeps metadata by file content. Only paths handed to this
//! session can be opened. Changing a path never grants another read.
use {
    super::film::Recipe,
    rusqlite::{Connection, OptionalExtension, params},
    serde::Serialize,
    std::{
        collections::{BTreeMap, btree_map::Entry},
        fs,
        path::Path,
    },
};

pub(super) struct Catalogue(Connection);

/// The exact variant and metadata written by a successful batch. Reading
/// the active number after commit could pick up another window's switch.
pub(super) struct Applied {
    pub variant: Variant,
    pub notes: Notes,
}

/// The stored bytes are an optimistic revision token, including absence for
/// the implicit first variant. This also works with existing schema 1 files.
#[derive(Clone, PartialEq)]
pub(super) struct Variant {
    number: i64,
    raw: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) enum Edit {
    Editable(Recipe),
    Future,
}

#[derive(Debug)]
pub(super) enum ReadError {
    Database(rusqlite::Error),
    Malformed,
    MissingVariant,
}

impl From<ReadError> for String {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::Database(error) => problem(error),
            ReadError::Malformed => "Invalid stored recipe.".into(),
            ReadError::MissingVariant => "The current variant is missing.".into(),
        }
    }
}

impl Variant {
    pub fn edit(&self) -> Result<Edit, ReadError> {
        let Some(raw) = &self.raw else {
            if self.number != 0 {
                return Err(ReadError::MissingVariant);
            }
            return Ok(Edit::Editable(Recipe::default()));
        };
        let value: serde_json::Value =
            serde_json::from_str(raw).map_err(|_| ReadError::Malformed)?;
        if ["version", "profile"]
            .iter()
            .any(|k| value[*k].as_u64().is_some_and(|v| v > 1))
        {
            return Ok(Edit::Future);
        }
        let recipe = serde_json::from_value::<Recipe>(value)
            .map_err(|_| ReadError::Malformed)?
            .validate()
            .map_err(|_| ReadError::Malformed)?;
        Ok(Edit::Editable(recipe))
    }

    fn require_editable(&self) -> Result<(), String> {
        match self.edit()? {
            Edit::Editable(_) => Ok(()),
            Edit::Future => Err("This edit needs a newer Film Lab.".into()),
        }
    }
}

#[derive(Clone, Default, PartialEq, Serialize)]
pub(super) struct Notes {
    pub rating: u8,
    pub tags: String,
    pub album: String,
    pub variants: u32,
}

fn problem(error: rusqlite::Error) -> String {
    format!("Photo library: {error}")
}

impl Catalogue {
    pub fn open(root: &Path) -> Result<Self, String> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .recursive(true)
            .create(root)
            .map_err(|_| "Cannot create the photo library.")?;
        let path = root.join("photos.sqlite");
        let db = Connection::open(&path).map_err(problem)?;
        db.busy_timeout(std::time::Duration::from_secs(2))
            .map_err(problem)?;
        let version: u32 = db
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(problem)?;
        if version > 1 {
            return Err("This catalogue was made by a newer Film Lab.".into());
        }
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL;")
            .map_err(problem)?;
        if version == 0 {
            db.execute_batch("BEGIN IMMEDIATE;
                CREATE TABLE IF NOT EXISTS originals(id TEXT PRIMARY KEY, rating INTEGER NOT NULL DEFAULT 0, tags TEXT NOT NULL DEFAULT '', current INTEGER NOT NULL DEFAULT 0);
                CREATE TABLE IF NOT EXISTS variants(id TEXT REFERENCES originals, number INTEGER, recipe TEXT NOT NULL, PRIMARY KEY(id,number));
                CREATE TABLE IF NOT EXISTS collections(name TEXT PRIMARY KEY);
                CREATE TABLE IF NOT EXISTS membership(id TEXT PRIMARY KEY REFERENCES originals, album TEXT REFERENCES collections);
                CREATE TABLE IF NOT EXISTS locations(path TEXT PRIMARY KEY, id TEXT REFERENCES originals, stamp TEXT);
                PRAGMA user_version=1;
                COMMIT;").map_err(problem)?;
        }
        Ok(Self(db))
    }

    pub fn record(&self, id: &str, path: &Path, stamp: &str) -> Result<(), String> {
        self.0
            .execute("INSERT OR IGNORE INTO originals(id) VALUES(?1)", [id])
            .map_err(problem)?;
        self.0
            .execute(
                "INSERT OR REPLACE INTO locations(path,id,stamp) VALUES(?1,?2,?3)",
                params![path.to_string_lossy(), id, stamp],
            )
            .map_err(problem)?;
        Ok(())
    }

    pub fn lookup(&self, path: &Path, stamp: &str) -> Result<Option<String>, ReadError> {
        self.0
            .query_row(
                "SELECT id FROM locations WHERE path=?1 AND stamp=?2",
                params![path.to_string_lossy(), stamp],
                |r| r.get(0),
            )
            .optional()
            .map_err(ReadError::Database)
    }

    pub fn notes(&self, id: &str) -> Result<Notes, String> {
        Self::read_notes(&self.0, id)
    }

    fn read_notes(db: &Connection, id: &str) -> Result<Notes, String> {
        db.query_row(
            "SELECT rating,tags,coalesce(album,''),(SELECT count(*) FROM variants WHERE id=?1)
            FROM originals LEFT JOIN membership USING(id) WHERE id=?1",
            [id],
            |r| {
                Ok(Notes {
                    rating: r.get(0)?,
                    tags: r.get(1)?,
                    album: r.get(2)?,
                    variants: r.get(3)?,
                })
            },
        )
        .map_err(problem)
    }

    pub fn organize(
        &mut self,
        id: &str,
        rating: u8,
        tags: &str,
        album: &str,
    ) -> Result<(), String> {
        if rating > 5 || tags.len() > 500 || album.len() > 128 {
            return Err("Choose 0–5 stars, a short album name and up to 500 bytes of tags.".into());
        }
        let tx = self.0.transaction().map_err(problem)?;
        tx.execute(
            "UPDATE originals SET rating=?1,tags=?2 WHERE id=?3",
            params![rating, tags.trim(), id],
        )
        .map_err(problem)?;
        tx.execute("DELETE FROM membership WHERE id=?1", [id])
            .map_err(problem)?;
        if !album.trim().is_empty() {
            tx.execute("INSERT OR IGNORE INTO collections VALUES(?1)", [
                album.trim()
            ])
            .map_err(problem)?;
            tx.execute("INSERT INTO membership VALUES(?1,?2)", params![
                id,
                album.trim()
            ])
            .map_err(problem)?;
        }
        tx.commit().map_err(problem)
    }

    fn at(db: &Connection, id: &str, number: i64) -> Result<Variant, String> {
        let raw = db
            .query_row(
                "SELECT recipe FROM variants WHERE id=?1 AND number=?2",
                params![id, number],
                |r| r.get(0),
            )
            .optional()
            .map_err(problem)?;
        Ok(Variant { number, raw })
    }

    fn current(db: &Connection, id: &str) -> Result<Variant, ReadError> {
        db.query_row(
            "SELECT current,recipe FROM originals o LEFT JOIN variants v
            ON o.id=v.id AND v.number=o.current WHERE o.id=?1",
            [id],
            |row| {
                Ok(Variant {
                    number: row.get(0)?,
                    raw: row.get(1)?,
                })
            },
        )
        .map_err(ReadError::Database)
    }

    pub fn active(&self, id: &str) -> Result<Variant, ReadError> {
        Self::current(&self.0, id)
    }

    pub fn recipe(&self, id: &str) -> Result<Option<Recipe>, String> {
        let variant = self.active(id)?;
        match variant.edit()? {
            Edit::Editable(recipe) => Ok(variant.raw.map(|_| recipe)),
            Edit::Future => Err("This edit needs a newer Film Lab.".into()),
        }
    }

    fn check(db: &Connection, id: &str, expected: &Variant) -> Result<(), String> {
        if Self::at(db, id, expected.number)? != *expected {
            return Err(
                "This variant changed in another editor. Reopen the photo before saving.".into(),
            );
        }
        Ok(())
    }

    fn write(db: &Connection, id: &str, number: i64, recipe: Recipe) -> Result<Variant, String> {
        let text = serde_json::to_string(&recipe.validate()?).map_err(|_| "Cannot encode edit.")?;
        db.execute(
            "INSERT INTO variants(id,number,recipe) VALUES(?1,?2,?3)
            ON CONFLICT(id,number) DO UPDATE SET recipe=excluded.recipe",
            params![id, number, text],
        )
        .map_err(problem)?;
        Ok(Variant {
            number,
            raw: Some(text),
        })
    }

    pub fn save(
        &mut self,
        id: &str,
        expected: &Variant,
        recipe: Recipe,
        duplicate: bool,
    ) -> Result<Variant, String> {
        expected.require_editable()?;
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(problem)?;
        Self::check(&tx, id, expected)?;
        let saved = if duplicate {
            if expected.raw.is_none() {
                Self::write(&tx, id, expected.number, recipe)?;
            }
            Self::append(&tx, id, recipe)?
        } else {
            Self::write(&tx, id, expected.number, recipe)?
        };
        tx.commit().map_err(problem)?;
        Ok(saved)
    }

    fn append(db: &Connection, id: &str, recipe: Recipe) -> Result<Variant, String> {
        let number = db
            .query_row(
                "SELECT coalesce(max(number),-1)+1 FROM variants WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .map_err(problem)?;
        let saved = Self::write(db, id, number, recipe)?;
        db.execute("UPDATE originals SET current=?2 WHERE id=?1", params![
            id, number
        ])
        .map_err(problem)?;
        Ok(saved)
    }

    pub fn apply<'a>(
        &mut self,
        ids: impl IntoIterator<Item = &'a str>,
        recipe: Recipe,
    ) -> Result<BTreeMap<&'a str, Applied>, String> {
        let mut applied = BTreeMap::new();
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(problem)?;
        for id in ids {
            let Entry::Vacant(entry) = applied.entry(id) else {
                continue;
            };
            let old = Self::current(&tx, id)?;
            old.require_editable()?;
            if old.raw.is_none() {
                Self::write(&tx, id, old.number, Recipe::default())?;
            }
            let variant = Self::append(&tx, id, recipe)?;
            let notes = Self::read_notes(&tx, id)?;
            entry.insert(Applied { variant, notes });
        }
        tx.commit().map_err(problem)?;
        Ok(applied)
    }

    pub fn next(&self, id: &str, old: &Variant) -> Result<Variant, ReadError> {
        self.0
            .query_row(
                "SELECT number,recipe FROM variants WHERE id=?1
            ORDER BY number<=?2,number LIMIT 1",
                params![id, old.number],
                |r| {
                    Ok(Variant {
                        number: r.get(0)?,
                        raw: r.get(1)?,
                    })
                },
            )
            .map_err(ReadError::Database)
    }

    pub fn activate(&mut self, id: &str, candidate: &Variant) -> Result<(), String> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(problem)?;
        Self::check(&tx, id, candidate)?;
        tx.execute("UPDATE originals SET current=?2 WHERE id=?1", params![
            id,
            candidate.number
        ])
        .map_err(problem)?;
        tx.commit().map_err(problem)
    }

    pub fn backup(&self, root: &Path) -> Result<(), String> {
        let dest = root.join("backup.sqlite");
        let stage = tempfile::tempdir_in(root).map_err(|_| "Cannot stage backup.")?;
        let temp = stage.path().join("backup.sqlite");
        self.0
            .execute("VACUUM INTO ?1", [temp.to_string_lossy()])
            .map_err(problem)?;
        fs::rename(temp, dest).map_err(|_| "Cannot publish backup.".into())
    }
}
