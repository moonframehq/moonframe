//! Folders, what is unread, and what `app.chat.history` says of it all.

use {
    super::{
        db::{Db, Fault, Result},
        names::one_line,
        pages::folder_name,
        words,
    },
    rusqlite::params,
    serde_json::{Value, json},
};

/// The most folders, as each is in every publish, and the longest name, in
/// characters.
const MOST: usize = 200;
const MAX_NAME: usize = 60;

impl Db {
    /// `app.chat.history`, but its `revision`.
    pub(super) fn summary(&self) -> Result<Value> {
        let counts: Vec<(Option<i64>, i64)> = self.all(
            "SELECT folder, count(*) FROM chats GROUP BY folder",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let unread: Vec<(Option<i64>, i64)> = self.all(
            "SELECT folder, count(*) FROM chats WHERE unread = 1 GROUP BY folder",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let of = |counts: &[(Option<i64>, i64)], id: i64| {
            let found = counts.iter().find(|(folder, _)| *folder == Some(id));
            found.map_or(0, |(_, count)| *count)
        };
        let folders: Vec<Value> = self
            .folders()?
            .into_iter()
            .map(|(id, name)| {
                json!({
                    "id": folder_name(id), "name": name,
                    "count": of(&counts, id), "unread": of(&unread, id),
                })
            })
            .collect();
        let all = |counts: &[(Option<i64>, i64)]| counts.iter().map(|(_, n)| n).sum::<i64>();
        Ok(json!({
            "total": all(&counts), "unread": all(&unread), "folders": folders,
            "keep": self.keep()?.value(),
        }))
    }

    /// Each folder and its name, by name.
    fn folders(&self) -> Result<Vec<(i64, String)>> {
        let mut folders = self.all("SELECT id, name FROM folders", [], |row| {
            Ok((row.get(0)?, row.get::<_, String>(1)?))
        })?;
        folders.sort_by_cached_key(|(id, name)| (plain(name), *id));
        Ok(folders)
    }

    pub(super) fn new_folder(&self, name: &str) -> Result<i64> {
        let name = self.name(name, None)?;
        if self.folders()?.len() >= MOST {
            return Err(format!("There are already {MOST} folders. Delete one first.").into());
        }
        self.run("INSERT INTO folders (name) VALUES (?)", [name])?;
        Ok(self.sqlite.last_insert_rowid())
    }

    /// Makes the folder `name` with `owner`'s `chat` in it, or neither.
    pub(super) fn new_folder_of(
        &self,
        owner: &str,
        chat: &str,
        name: &str,
        now: u64,
    ) -> Result<i64> {
        self.whole(|db| {
            let id = db.new_folder(name)?;
            db.put_in(owner, chat, Some(id), now)?;
            Ok(id)
        })
    }

    pub(super) fn rename_folder(&self, id: i64, name: &str) -> Result<()> {
        let name = self.name(name, Some(id))?;
        found(
            self.run("UPDATE folders SET name = ? WHERE id = ?", params![
                name, id
            ])?,
            "no such folder",
        )
    }

    /// Deletes a folder. Its chats are in none then.
    pub(super) fn delete_folder(&self, id: i64, now: u64) -> Result<()> {
        self.whole(|db| {
            db.release_folder(id, now)?;
            found(
                db.run("DELETE FROM folders WHERE id = ?", [id])?,
                "no such folder",
            )
        })
    }

    /// `name` as a folder may have it: some words that no other has.
    fn name(&self, name: &str, own: Option<i64>) -> Result<String> {
        let name = one_line(name, MAX_NAME).ok_or("A folder needs a name.")?;
        let taken = self
            .folders()?
            .into_iter()
            .any(|(id, other)| Some(id) != own && other.to_lowercase() == name.to_lowercase());
        if taken {
            return Err(format!("There is already a folder named “{name}”.").into());
        }
        Ok(name)
    }

    /// Puts `owner`'s `chat` in `folder`, or in none.
    pub(super) fn file(
        &self,
        owner: &str,
        chat: &str,
        folder: Option<i64>,
        now: u64,
    ) -> Result<()> {
        if let Some(id) = folder {
            let there = self.one("SELECT 1 FROM folders WHERE id = ?", [id], |_| Ok(()))?;
            there.ok_or("no such folder")?;
        }
        self.whole(|db| db.put_in(owner, chat, folder, now))
    }

    /// The same for a folder there is, within a transaction.
    fn put_in(&self, owner: &str, chat: &str, folder: Option<i64>, now: u64) -> Result<()> {
        self.releasing(chat, now, |db| db.change("folder", owner, chat, &folder))
    }

    pub(super) fn favorite(&self, owner: &str, chat: &str, on: bool, now: u64) -> Result<()> {
        self.whole(|db| db.releasing(chat, now, |db| db.change("favorite", owner, chat, &on)))
    }

    pub(super) fn read(&self, owner: &str, chat: &str, read: bool) -> Result<()> {
        self.change("unread", owner, chat, &!read)
    }

    pub(super) fn read_all(&self) -> Result<()> {
        self.run("UPDATE chats SET unread = 0 WHERE unread = 1", [])?;
        Ok(())
    }

    fn change(
        &self,
        field: &'static str,
        owner: &str,
        chat: &str,
        value: &dyn rusqlite::ToSql,
    ) -> Result<()> {
        let sql = format!("UPDATE chats SET {field} = ? WHERE id = ? AND owner = ?");
        found(self.run(&sql, params![value, chat, owner])?, "no such chat")
    }
}

fn found(changed: usize, or: &str) -> Result<()> {
    if changed == 0 {
        return Err(Fault::from(or));
    }
    Ok(())
}

/// `name` as folders are sorted.
fn plain(name: &str) -> String {
    let mut plain = String::new();
    words::plain(name, &mut plain);
    plain
}
