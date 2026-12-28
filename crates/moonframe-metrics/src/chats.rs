//! The app's chats, as the `chat` provider saves them.

use {
    serde_json::Value,
    std::{
        collections::HashSet,
        env, fs,
        path::{Path, PathBuf},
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

/// None, without such a file.
pub(crate) fn read(file: &Path) -> Saved {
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
        found.programs.extend(program(chat));
    }
    // The one started ahead of the next chat.
    found.programs.extend(program(&saved["warm"]));
    found
}

fn program(record: &Value) -> Option<u32> {
    record["pid"].as_u64().and_then(|pid| pid.try_into().ok())
}
