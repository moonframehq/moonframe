//! An agent that is not installed here: which one new chats start with
//! instead, and what a chat that could not start tells the user.

use {
    crate::{offers::Offer, program, recording},
    herdr_chat_protocol::Agent,
    moonkit_agents::{Selection, select_agent},
    std::{
        ffi::OsStr,
        fs::File,
        io::{self, Read as _, Seek as _, SeekFrom},
        path::Path,
    },
};

/// The most of the program's own words shown.
const WORDS: usize = 300;
/// How much of the end of a log its last words are looked for in.
const LOG_TAIL: u64 = 64 << 10;

/// The agent new chats start with: `chosen`, the app's setting, unless it is
/// not among the `installed` and another is. With none installed, or none
/// looked for yet, it stays `chosen`.
pub(crate) fn default<'a>(chosen: &'a str, installed: &'a [String]) -> &'a str {
    let chosen = moonframe_chat_view::agent_id(chosen);
    // Scripted replies can be chosen explicitly but never stand in for an agent.
    let available = installed
        .iter()
        .map(String::as_str)
        .filter(|&agent| agent != recording::AGENT || agent == chosen);
    // A built-in offer may still need setup. Prefer an installed external
    // agent unless the user picked the built-in or it is the only choice.
    let external = available.clone().any(|agent| agent != "moltis");
    let available = available.filter(|&agent| agent != "moltis" || chosen == agent || !external);
    select_agent(Some(chosen), available)
        .map(Selection::agent)
        .unwrap_or(chosen)
}

/// Why `agent`'s chat did not start, for the user: that it is not installed,
/// else what the program last wrote to its `log`, else `error`. It runs the
/// program, for a few seconds at most and only while not `cancelled`, so never
/// on the main thread.
pub(crate) fn why(
    error: String,
    agent: &str,
    program: &Path,
    path: &OsStr,
    log: Option<&Path>,
    cancelled: &dyn Fn() -> bool,
) -> String {
    program::installed(program, path, cancelled)
        .and_then(|installed| not_installed(agent, &installed))
        .or_else(|| last_words(&tail(log?).ok()?))
        .unwrap_or(error)
}

fn not_installed(agent: &str, installed: &[Offer]) -> Option<String> {
    let agent = moonframe_chat_view::agent_id(agent);
    if installed.iter().any(|offer| offer.agent == agent) {
        return None;
    }
    if agent == program::goose::ID {
        return Some(program::goose::MISSING.into());
    }
    let agent = name(agent);
    Some(match installed.first() {
        Some(other) => format!(
            "{agent} is not installed here. Install it, or start a new chat with another agent, \
             such as {}.",
            name(&other.agent)
        ),
        None => {
            format!("{agent} is not installed here. Install it and sign in, then start a new chat.")
        },
    })
}

/// The end of the file at `path`, however long it is.
fn tail(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(LOG_TAIL);
    file.seek(SeekFrom::Start(start))?;
    let mut end = Vec::new();
    // It may still be written to.
    file.take(LOG_TAIL).read_to_end(&mut end)?;
    Ok(String::from_utf8_lossy(&end).into_owned())
}

/// The last line the program itself wrote (`sheprd-acp: …`), without its name.
fn last_words(log: &str) -> Option<String> {
    let line = log.lines().rev().find_map(|line| {
        program::PROGRAMS
            .iter()
            .find_map(|program| line.strip_prefix(program)?.strip_prefix(": "))
    })?;
    let line = line.trim();
    (!line.is_empty()).then(|| line.chars().take(WORDS).collect())
}

fn name(agent: &str) -> &str {
    moonframe_chat_view::agent_id(agent)
        .parse::<Agent>()
        .map_or(moonframe_chat_view::agent_label(agent), |agent| {
            moonframe_chat_view::agent_label(agent.display_name())
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
