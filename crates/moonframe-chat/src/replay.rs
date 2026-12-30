//! What was said in some chats, for a replay of the window they showed in
//! (moonframe-replay): its log only names them.

pub use moonframe_chat_view::{said_line, said_opening};

use {
    rusqlite::{Connection, OpenFlags},
    std::{collections::HashSet, path::Path},
};

/// Each text of `chats` in the history at `path`, with its chat's id. Reads
/// only, beside an app that may be writing.
pub fn said_in(path: &Path, chats: &[&str]) -> Result<Vec<(String, String)>, String> {
    let read = || {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut texts = db.prepare(
            "SELECT messages.text FROM messages JOIN chats ON chats.n = messages.chat
             WHERE chats.id = ? ORDER BY messages.at",
        )?;
        let mut said = Vec::new();
        for chat in chats.iter().collect::<HashSet<_>>() {
            for text in texts.query_map([chat], |row| row.get(0))? {
                said.push(((*chat).to_string(), text?));
            }
        }
        Ok(said)
    };
    read().map_err(|error: rusqlite::Error| format!("{}: {error}", path.display()))
}
