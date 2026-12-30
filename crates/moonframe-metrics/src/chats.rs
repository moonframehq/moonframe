//! The app's chats, as the `chat` provider saves them: those it has loaded in a
//! file, and all of them, older ones too, in the history beside it.

use {
    crate::store::KEPT,
    rusqlite::{Connection, OpenFlags},
    serde_json::Value,
    std::{
        collections::HashSet,
        env, fs,
        path::{Path, PathBuf},
        time::Duration,
    },
};

/// One chat: its agent, by its name for the `chat` provider, and the agent's
/// own name for the session.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Chat {
    pub(crate) agent: String,
    pub(crate) session: String,
    /// When the app got it, in Unix milliseconds: one had elsewhere and carried
    /// on here used tokens before that.
    pub(crate) since: i64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Saved {
    /// Those on this computer that began.
    pub(crate) chats: Vec<Chat>,
    /// The agents and the folders they work in, each pair once.
    pub(crate) folders: HashSet<(String, PathBuf)>,
    /// The process ids their programs had, which others may have since.
    pub(crate) programs: HashSet<u32>,
}

/// Where this app's are saved.
pub(crate) fn file(home: &Path) -> PathBuf {
    let state = env::var_os("XDG_STATE_HOME").filter(|set| !set.is_empty());
    let state = state.map_or_else(|| home.join(".local/state"), PathBuf::from);
    let profile = moonframe_providers::profile().unwrap_or("default");
    state.join("moonframe/chat").join(format!("{profile}.json"))
}

/// None, without such a file. Older ones are those of the time shown by `now`.
pub(crate) fn read(file: &Path, now: i64) -> Saved {
    let saved: Value = fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut found = Saved::default();
    for chat in saved["chats"].as_array().into_iter().flatten() {
        // One on another computer has its log and its memory there.
        if !chat["host"].is_null() {
            continue;
        }
        if let (Some(agent), Some(session)) = (chat["agent"].as_str(), chat["session"].as_str()) {
            found.chats.push(Chat {
                agent: agent.to_owned(),
                session: session.to_owned(),
                since: chat["created"].as_i64().unwrap_or_default(),
            });
        }
        if let (Some(agent), Some(cwd)) = (chat["agent"].as_str(), chat["cwd"].as_str()) {
            found.folders.insert((agent.to_owned(), cwd.into()));
        }
        found.programs.extend(program(chat));
    }
    // The one started ahead of the next chat.
    found.programs.extend(program(&saved["warm"]));
    let history = file.with_extension("sqlite");
    if history.is_file() {
        match older(&history, now.saturating_sub(KEPT)) {
            Ok(older) => {
                for (chat, cwd) in older {
                    found.folders.insert((chat.agent.clone(), cwd));
                    found.chats.push(chat);
                }
            },
            Err(error) => tracing::warn!("metrics: cannot read the chats' history: {error}"),
        }
    }
    found
}

/// The chats on this computer in the history at `path` that changed since
/// `since`. It is only read, and of a chat only this. With each, the
/// folder it works in.
fn older(path: &Path, since: i64) -> Result<Vec<(Chat, PathBuf)>, rusqlite::Error> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let history = Connection::open_with_flags(path, flags)?;
    history.busy_timeout(Duration::from_secs(1))?;
    let mut query = history.prepare(
        "SELECT agent, session, created, cwd FROM chats
         WHERE session IS NOT NULL AND updated >= ?1 AND n NOT IN (SELECT chat FROM hosts)",
    )?;
    let chats = query.query_map([since], |row| {
        let chat = Chat {
            agent: row.get(0)?,
            session: row.get(1)?,
            since: row.get(2)?,
        };
        Ok((chat, row.get::<_, String>(3)?.into()))
    })?;
    chats.collect()
}

fn program(record: &Value) -> Option<u32> {
    record["pid"].as_u64().and_then(|pid| pid.try_into().ok())
}
