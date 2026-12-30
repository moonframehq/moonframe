//! What was said in some chats, for a replay of the window they showed in
//! (moonframe-replay): its log only names them.

pub use moonframe_chat_view::{said_line, said_opening};

use {
    moonframe_chat_view::said_with_files,
    rusqlite::{Connection, OpenFlags},
    std::{collections::BTreeSet, path::Path},
};

/// A message in the history, as a window shows it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Message {
    /// The id of its chat.
    pub chat: String,
    /// The user's own, rather than the agent's.
    pub user: bool,
    pub text: String,
}

/// Each message of `chats` in the history at `path`. Reads only, beside an app
/// that may be writing.
pub fn said_in(path: &Path, chats: &BTreeSet<&str>) -> Result<Vec<Message>, String> {
    let read = || {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut messages = db.prepare(
            "SELECT messages.user, messages.text, messages.files
             FROM messages JOIN chats ON chats.n = messages.chat
             WHERE chats.id = ? ORDER BY messages.at",
        )?;
        let mut said = Vec::new();
        for chat in chats {
            let found = messages.query_map([chat], |row| {
                let (user, text): (bool, String) = (row.get(0)?, row.get(1)?);
                let files = usize::try_from(row.get::<_, i64>(2)?).unwrap_or_default();
                Ok(Message {
                    chat: (*chat).to_owned(),
                    text: match user {
                        true => said_with_files(&text, files).0,
                        false => text,
                    },
                    user,
                })
            })?;
            for message in found {
                said.push(message?);
            }
        }
        Ok(said)
    };
    read().map_err(|error: rusqlite::Error| format!("{}: {error}", path.display()))
}
