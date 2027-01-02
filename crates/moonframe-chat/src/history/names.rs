//! What the user calls a chat. It stays over the title its agent gives, also
//! when the agent changes that, until they take it back:
//! - `{ rename_chat = chat, name }` is answered with its `title`, and `named`
//!   while that is the user's; an empty `name` gives its own title back;
//! - `{ about_chat = chat }` is answered with these too, and the `folder` it is
//!   in, if any.

use {
    super::{
        db::{Db, Result},
        pages::folder_name,
        said::Said,
        save::first_line,
    },
    rusqlite::params,
    serde_json::{Value, json},
    std::collections::HashMap,
};

/// The longest name, in characters.
const MAX_NAME: usize = 120;

/// What a chat is called now, by whom.
pub(super) enum Title {
    /// The user's name for it.
    Given(String),
    /// Its agent's, or how it began.
    Agents(String),
}

impl Title {
    pub(super) fn text(&self) -> &str {
        let (Self::Given(text) | Self::Agents(text)) = self;
        text
    }

    pub(super) fn is_given(&self) -> bool {
        matches!(self, Self::Given(_))
    }
}

impl Db {
    /// Each chat the user named, by its id.
    pub(super) fn names(&self) -> Result<HashMap<String, String>> {
        let names = self.all(
            "SELECT chats.id, name FROM names JOIN chats ON n = names.chat",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(names.into_iter().collect())
    }

    /// What the user calls the chat `n`.
    pub(super) fn name_of(&self, n: i64) -> Result<Option<String>> {
        self.one("SELECT name FROM names WHERE chat = ?", [n], |row| {
            row.get(0)
        })
    }

    /// The agent calls the chat `n`, which the user named, `title` now.
    pub(super) fn was(&self, n: i64, title: &str) -> Result<()> {
        self.run(
            "UPDATE names SET was = ?2 WHERE chat = ?1 AND was IS NOT ?2",
            params![n, title],
        )?;
        Ok(())
    }

    /// Calls `owner`'s `chat` `name`, or as its agent does when that is empty.
    pub(super) fn rename(&self, owner: &str, chat: &str, name: &str) -> Result<Title> {
        let name = one_line(name, MAX_NAME);
        self.whole(|db| {
            let found = db.one(
                "SELECT n, title, names.was FROM chats LEFT JOIN names ON names.chat = n
                 WHERE id = ? AND owner = ?",
                [chat, owner],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            let (n, title, was): (i64, String, Option<String>) = found.ok_or("no such chat")?;
            let was = was.unwrap_or(title);
            let said = db.messages(n)?;
            let all: Vec<&Said> = said.iter().collect();
            let title = match name {
                Some(name) => {
                    db.run(
                        "INSERT INTO names (chat, name, was) VALUES (?1, ?2, ?3)
                         ON CONFLICT (chat) DO UPDATE SET name = ?2",
                        params![n, name, was],
                    )?;
                    Title::Given(name)
                },
                None => {
                    db.run("DELETE FROM names WHERE chat = ?", [n])?;
                    Title::Agents(match was.is_empty() {
                        true => first_line(&all).unwrap_or_default(),
                        false => was,
                    })
                },
            };
            db.run("UPDATE chats SET title = ? WHERE n = ?", params![
                title.text(),
                n
            ])?;
            db.index(n, title.text(), &all)?;
            Ok(title)
        })
    }

    /// What `{ about_chat = chat }` is answered with.
    pub(super) fn about(&self, owner: &str, chat: &str) -> Result<Value> {
        let found = self.one(
            "SELECT title, folder, names.name IS NOT NULL
             FROM chats LEFT JOIN names ON names.chat = n WHERE id = ? AND owner = ?",
            [chat, owner],
            |row| {
                Ok(json!({
                    "chat": chat,
                    "title": row.get::<_, String>(0)?,
                    "folder": row.get::<_, Option<i64>>(1)?.map(folder_name),
                    "named": row.get::<_, bool>(2)?,
                }))
            },
        )?;
        found.ok_or_else(|| "no such chat".into())
    }
}

/// `text` on one line, of at most `most` characters, or none when nothing is
/// left of it.
pub(super) fn one_line(text: &str, most: usize) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let line: String = words
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect();
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_owned())
}
