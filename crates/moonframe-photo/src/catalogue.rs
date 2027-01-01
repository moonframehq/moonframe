//! SQLite keeps metadata by file content. Only paths handed to this
//! session can be opened. Changing a path never grants another read.
use {
    super::film::Recipe,
    rusqlite::{Connection, OptionalExtension, params},
    serde::Serialize,
    std::{fs, path::Path},
};

pub(super) struct Catalogue(Connection);

#[derive(Clone, Default, Serialize)]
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

    pub fn lookup(&self, path: &Path, stamp: &str) -> Option<String> {
        self.0
            .query_row(
                "SELECT id FROM locations WHERE path=?1 AND stamp=?2",
                params![path.to_string_lossy(), stamp],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn notes(&self, id: &str) -> Result<Notes, String> {
        self.0
            .query_row(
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

    pub fn recipe(&self, id: &str) -> Result<Option<Recipe>, String> {
        Self::read_recipe(&self.0, id)
    }

    fn read_recipe(db: &Connection, id: &str) -> Result<Option<Recipe>, String> {
        let raw: Option<String> = db
            .query_row(
                "SELECT v.recipe FROM variants v JOIN originals o
             ON o.id=v.id AND o.current=v.number WHERE o.id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(problem)?;
        raw.map(|text| {
            serde_json::from_str::<Recipe>(&text)
                .map_err(|_| "Unrecognized edit preserved read-only.".to_owned())?
                .validate()
        })
        .transpose()
    }

    pub fn save(&mut self, id: &str, recipe: Recipe, new_variant: bool) -> Result<(), String> {
        self.save_many(&[id], recipe, new_variant)
    }

    pub fn save_many(
        &mut self,
        ids: &[&str],
        recipe: Recipe,
        new_variant: bool,
    ) -> Result<(), String> {
        let text = serde_json::to_string(&recipe.validate()?).map_err(|_| "Cannot encode edit.")?;
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(problem)?;
        for id in ids {
            // Validate inside the write transaction. A newer edit anywhere in
            // a batch leaves the whole selection unchanged.
            Self::read_recipe(&tx, id)?;
            if new_variant {
                tx.execute(
                    "UPDATE originals SET current=(
                    SELECT coalesce(max(number),-1)+1 FROM variants WHERE id=?1)
                    WHERE id=?1",
                    [id],
                )
                .map_err(problem)?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO variants(id,number,recipe)
                SELECT id,current,?2 FROM originals WHERE id=?1",
                params![id, text],
            )
            .map_err(problem)?;
        }
        tx.commit().map_err(problem)
    }

    pub fn next_variant(&mut self, id: &str) -> Result<(), String> {
        self.0.execute("UPDATE originals SET current=(current+1) % max(1,(SELECT count(*) FROM variants WHERE id=?1)) WHERE id=?1",[id]).map_err(problem)?;
        Ok(())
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
