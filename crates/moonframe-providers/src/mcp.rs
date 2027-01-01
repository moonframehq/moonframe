//! The MCP servers the app offers every agent session its native providers
//! start, `acp`'s runs and `chat`'s chats alike: the app's own tools for
//! its agents, such as `moonframe mcp diagrams`. One list, set once at
//! launch, read as each session starts.

// keep-sorted start
pub mod caller;
pub mod elsewhere;
#[cfg(feature = "passes")]
pub mod pass;
pub mod socket;
pub mod stdio;
// keep-sorted end

use {
    serde_json::Value,
    std::sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

/// The credential destination a view can show without publishing userinfo,
/// paths, queries or fragments. Normalize escaped hosts and international names.
pub fn server_origin(address: &str) -> Option<String> {
    let url = url::Url::parse(address).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

/// What lists the servers, as ACP's `session/new` lists them
/// (`{ name, command, args, env }`).
static OFFERED: Mutex<Option<fn() -> Vec<Value>>> = Mutex::new(None);
type Scoped = fn(&str) -> Vec<Value>;
static SCOPED: Mutex<Option<Scoped>> = Mutex::new(None);
type Windowed = fn(&str, bool) -> Vec<Value>;
static WINDOWED: Mutex<Option<Windowed>> = Mutex::new(None);

/// Additional servers granted only to runs started by a particular mod.
pub fn offer_scoped(servers: Scoped) {
    if let Ok(mut scoped) = SCOPED.lock() {
        *scoped = Some(servers);
    }
}

/// Offers what `servers` lists for a window, by its mod's name, to the agent
/// of the chat that writes it, and to no other chat. The second argument
/// says the provider just allocated a new numbered folder for this chat.
pub fn offer_windowed(servers: Windowed) {
    if let Ok(mut windowed) = WINDOWED.lock() {
        *windowed = Some(servers);
    }
}

type Chats = fn(Option<&str>) -> Vec<Value>;
static CHATS: Mutex<Option<Chats>> = Mutex::new(None);

/// Offers what `servers` lists to each chat, by the window it writes if it
/// writes one, and to no other session. It is asked on the chat's own thread,
/// so it may wait.
pub fn offer_chats(servers: Chats) {
    if let Ok(mut chats) = CHATS.lock() {
        *chats = Some(servers);
    }
}

/// Counts the times what a new chat would be offered changed.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Says that a new chat would be offered other tools than one before: a
/// plugin came, went or changed its own.
pub fn changed() {
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Which offer is made now: a chat started ahead under another starts afresh.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// See [`trust`].
static TRUSTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Names every tool of the servers offered that the user lets agents use
/// without asking, as agents name them: `mcp__<server>__<tool>`.
pub fn trust(tools: Vec<String>) {
    if let Ok(mut trusted) = TRUSTED.lock() {
        *trusted = tools;
    }
}

/// Whether `tool` is one of those [`trust`] named last.
pub fn is_trusted(tool: &str) -> bool {
    let trusted = TRUSTED.lock();
    trusted.is_ok_and(|trusted| trusted.iter().any(|one| one == tool))
}

type Words = fn() -> Option<String>;
static WORDS: Mutex<Vec<Words>> = Mutex::new(Vec::new());
static WINDOW_WORDS: Mutex<Vec<Words>> = Mutex::new(Vec::new());

/// Offers words for the agent of every new chat, before its first prompt:
/// what the user pinned for all of them to know. Each source of them adds its
/// own.
pub fn offer_words(words: Words) {
    if let Ok(mut offered) = WORDS.lock() {
        offered.push(words);
    }
}

/// Offers words only for chats that write a window beside them (never worktree
/// or quiet background chats).
pub fn offer_window_words(words: Words) {
    if let Ok(mut offered) = WINDOW_WORDS.lock() {
        offered.push(words);
    }
}

/// The words for a new chat, as they are now.
pub fn words() -> Option<String> {
    collect_words(&WORDS)
}

/// The words for a window-building chat alone, as they are now.
pub fn window_words() -> Option<String> {
    collect_words(&WINDOW_WORDS)
}

fn collect_words(slot: &Mutex<Vec<Words>>) -> Option<String> {
    let sources = slot.lock().ok()?.clone();
    let words: Vec<String> = sources.iter().filter_map(|words| words()).collect();
    (!words.is_empty()).then(|| words.join("\n\n"))
}

type Look = Box<dyn Fn(&str) -> Result<String, String> + Send + Sync>;
static LOOK: Mutex<Option<std::sync::Arc<Look>>> = Mutex::new(None);

/// Lets a provider read what a mod shows, as [`look`] does.
pub fn offer_look(look: Look) {
    if let Ok(mut offered) = LOOK.lock() {
        *offered = Some(std::sync::Arc::new(look));
    }
}

/// What the mod `name` shows, an element a line, and what is wrong with it. It
/// waits on the app's window, so it is for a thread that may.
pub fn look(name: &str) -> Result<String, String> {
    let look = LOOK.lock().ok().and_then(|slot| slot.clone());
    look.ok_or("the app has no window")?(name)
}

/// The user's own servers picked for a chat, by name: on or off.
pub type Picks = std::collections::BTreeMap<String, bool>;
type Pick = Box<dyn Fn(&str, &Picks) -> Result<(), String> + Send + Sync>;
static PICK: Mutex<Option<std::sync::Arc<Pick>>> = Mutex::new(None);

/// Says what keeps the user's own servers by chat, for [`pick`].
pub fn offer_pick(pick: Pick) {
    if let Ok(mut offered) = PICK.lock() {
        *offered = Some(std::sync::Arc::new(pick));
    }
}

/// Gives the new chat that writes `window` the servers of `picks`, in place of
/// what a chat of that name had. Once it returns, an agent asked in that chat
/// has no other.
pub fn pick(window: &str, picks: &Picks) -> Result<(), String> {
    let pick = PICK.lock().ok().and_then(|slot| slot.clone());
    let Some(pick) = pick else {
        return Ok(());
    };
    pick(window, picks)
}

/// The servers for a chat by `agent`, and those for its own `window`, whose
/// name `{window}` in the arguments of the others becomes. `chat` is the
/// chat's fallback caller id (e.g. `chat:<id>`) for plugin tools when it
/// writes no window. The caller names both from what it started, never from
/// what one asked.
pub fn for_window(
    window: Option<&str>,
    chat: Option<&str>,
    agent: &str,
    numbered: bool,
) -> Vec<Value> {
    let mut result = offered();
    let windowed = WINDOWED.lock().ok().and_then(|slot| *slot);
    if let (Some(window), Some(list)) = (window, windowed) {
        // One that knows whose it is stands in for the one that does not.
        let own = list(window, numbered);
        result.retain(|server| own.iter().all(|own| own["name"] != server["name"]));
        result.extend(own);
    }
    let chats = CHATS.lock().ok().and_then(|slot| *slot);
    if let Some(list) = chats {
        result.extend(list(window.or(chat)));
    }
    fill(&mut result, "", agent, window.unwrap_or_default());
    result
}

/// The app keeps a list of the user's servers of its own.
static OWN_SERVERS: AtomicBool = AtomicBool::new(false);

/// Says that the app gives its chats the user's servers from a list of its
/// own, so none come from Sheprd's.
pub fn keeps_own_servers() {
    OWN_SERVERS.store(true, Ordering::Relaxed);
}

/// See [`keeps_own_servers`].
pub fn has_own_servers() -> bool {
    OWN_SERVERS.load(Ordering::Relaxed)
}

/// Use the trusted owner from the provider, never a caller-supplied argument.
pub fn for_owner(owner: &str, run: &str, agent: &str) -> Vec<Value> {
    let mut result = servers(run, agent);
    let scoped = SCOPED.lock().ok().and_then(|slot| *slot);
    if let Some(list) = scoped {
        result.extend(list(owner));
    }
    result
}

/// Offers what `servers` lists, asked again as each session starts (so a
/// setting changed since is followed), to every session from now on;
/// `{run}` and `{agent}` in their `args` are filled in per session.
pub fn offer(servers: fn() -> Vec<Value>) {
    if let Ok(mut offered) = OFFERED.lock() {
        *offered = Some(servers);
    }
}

/// The servers offered to the session of `run`, by `agent`: `{run}` and
/// `{agent}` in their arguments become those, so a server can tell whose
/// work it does. `run` is empty for a session the app keeps no run of.
pub fn servers(run: &str, agent: &str) -> Vec<Value> {
    let mut servers = offered();
    fill(&mut servers, run, agent, "");
    servers
}

fn offered() -> Vec<Value> {
    let offered = OFFERED.lock().ok().and_then(|offered| *offered);
    offered.map(|list| list()).unwrap_or_default()
}

/// Where `schema` has a list with no `items`: some models' services (Gemini's)
/// refuse every request that offers a tool with one. For tests of servers.
pub fn bare_lists(schema: &Value) -> Vec<String> {
    fn walk(at: &str, value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(fields) => {
                if fields.get("type").is_some_and(|kind| kind == "array")
                    && !fields.get("items").is_some_and(Value::is_object)
                {
                    found.push(at.to_owned());
                }
                for (key, value) in fields {
                    walk(&format!("{at}/{key}"), value, found);
                }
            },
            Value::Array(values) => {
                for (index, value) in values.iter().enumerate() {
                    walk(&format!("{at}/{index}"), value, found);
                }
            },
            _ => {},
        }
    }
    let mut found = Vec::new();
    walk("", schema, &mut found);
    found
}

fn fill(servers: &mut [Value], run: &str, agent: &str, window: &str) {
    for server in servers {
        if let Some(Value::Array(args)) = server.get_mut("args") {
            for arg in args {
                if let Value::String(text) = arg {
                    *text = text
                        .replace("{run}", run)
                        .replace("{agent}", agent)
                        .replace("{window}", window);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use {super::*, serde_json::json};

    #[test]
    fn a_list_that_does_not_say_what_it_holds_is_found() {
        let schema = json!({ "a": { "type": "array" }, "b": [{ "type": "array", "items": { "type": "string" } }] });
        assert_eq!(bare_lists(&schema), ["/a"]);
    }

    #[test]
    fn run_and_agent_are_filled_in_each_server_s_arguments() {
        let mut servers = vec![
            json!({"name": "a", "command": "/bin/a", "args": ["--run", "{run}", "--agent", "{agent}"], "env": []}),
            json!({"name": "b", "command": "/bin/b", "args": ["x{agent}y"], "env": []}),
        ];
        fill(&mut servers, "r1", "codex", "");
        assert_eq!(
            servers[0]["args"],
            json!(["--run", "r1", "--agent", "codex"])
        );
        assert_eq!(servers[1]["args"], json!(["xcodexy"]));
        // A session with no run gets an empty one.
        let mut servers =
            vec![json!({"name": "a", "command": "/bin/a", "args": ["{run}"], "env": []})];
        fill(&mut servers, "", "claude", "window-1");
        assert_eq!(servers[0]["args"], json!([""]));
    }
}
