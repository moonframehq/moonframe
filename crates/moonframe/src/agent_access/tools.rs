//! The tools mods give the agents of the user's chats (`agents.tools`),
//! through `moonframe mcp plugin`, a server for each mod that has any, under
//! its name; and what mods tell new chats (`app:brief`).
//!
//! A call reaches the mod's `update` in the front window, and waits for its
//! `app:answer`. An agent asks before each as its mode says: these are never
//! answered for the user, as the app's own are.

use {
    super::{Chosen, MAX_QUESTION, WAIT, Which, Windows, asker, confirmed, unasked},
    crate::presence,
    moonframe_core::{AgentTool, AgentTools, MAX_BRIEF, ToolAnswer},
    moonframe_providers::mcp::{socket, stdio::Server},
    serde::Deserialize,
    serde_json::{Map, Value, json},
    std::{
        collections::BTreeMap,
        io::{BufRead, Write},
        path::Path,
        sync::{
            Mutex, OnceLock, PoisonError,
            atomic::{AtomicU64, Ordering},
            mpsc,
        },
        time::Duration,
    },
};

/// Before a mod's name, in its server's: an agent's own servers keep theirs.
const PREFIX: &str = "plugin-";
/// How long a mod has to answer a call: a provider of its may be asked.
const ANSWERS: Duration = Duration::from_secs(60);

/// The app's windows, for the threads chats start on.
static WINDOWS: OnceLock<Mutex<Windows>> = OnceLock::new();

/// A call a mod has not answered yet.
struct Call {
    of: String,
    tell: mpsc::Sender<Result<String, String>>,
}

static CALLS: Mutex<BTreeMap<String, Call>> = Mutex::new(BTreeMap::new());

/// What each mod tells new chats, by its name.
static BRIEFS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn locked<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn reach(windows: &Windows) {
    let kept = WINDOWS.get_or_init(Mutex::default);
    *locked(kept) = windows.clone();
}

/// The servers of the mods that give tools, as ACP lists them, for the chat
/// that writes `window`, if it writes one. Waits on the app's window: never
/// for its thread.
pub(crate) fn servers(exe: &Path, window: Option<&str>) -> Vec<Value> {
    let Some(windows) = WINDOWS.get().map(|windows| locked(windows).clone()) else {
        return Vec::new();
    };
    let given = windows.on(Which::Front, WAIT, |app, _, _| Ok(app.agent_tools()));
    let given = match given {
        Ok((given, _)) => given,
        Err(error) => {
            tracing::warn!("a chat gets no plugin's tools: {error}");
            return Vec::new();
        },
    };
    if given.is_empty() {
        return Vec::new();
    }
    // It speaks for its chat as the app's own server does, with its pass.
    let Some(own) = super::server(exe, window) else {
        return Vec::new();
    };
    let shown = own["args"].as_array().map_or(&[][..], Vec::as_slice);
    given
        .iter()
        .map(|mod_| {
            let mut args = vec![json!("mcp"), json!("plugin"), json!("--mod"), json!(mod_.name)];
            // After `mcp app`.
            args.extend(shown.iter().skip(2).cloned());
            json!({ "name": format!("{PREFIX}{}", mod_.name), "command": exe, "args": args, "env": [] })
        })
        .collect()
}

/// What a plugin's server asks the app.
#[derive(Debug, Deserialize)]
#[serde(tag = "plugin", rename_all = "snake_case")]
enum Asked {
    Call {
        #[serde(rename = "mod")]
        name: String,
        tool: String,
        #[serde(default)]
        args: Value,
    },
    Tools {
        #[serde(rename = "mod")]
        name: String,
    },
}

/// The answer to a plugin's server; none to a line that is not from one.
pub(super) fn answer(
    windows: &Windows,
    line: &str,
    key: impl FnOnce() -> Result<&'static str, String>,
) -> Option<Result<Value, String>> {
    let line_: Value = serde_json::from_str(line).ok()?;
    line_.get("plugin")?;
    Some(asker(line, key).and_then(|who| {
        let asked = serde_json::from_value(line_).map_err(|error| error.to_string())?;
        match asked {
            Asked::Call { name, tool, args } => {
                call(windows, &who, (name, tool), &args).map(|text| json!({ "text": text }))
            },
            Asked::Tools { name } => {
                let find =
                    move |tools: Vec<AgentTools>| tools.into_iter().find(|one| one.name == name);
                let (found, _) = windows.on(Which::Front, WAIT, move |app, _, _| {
                    Ok(find(app.agent_tools()))
                })?;
                let tools = found.map(|found| found.tools).unwrap_or_default();
                Ok(json!({ "tools": tools.iter().map(listed).collect::<Vec<_>>() }))
            },
        }
    }))
}

/// `tool` as `tools/list` lists it.
fn listed(tool: &AgentTool) -> Value {
    let properties: Map<String, Value> = tool
        .takes
        .iter()
        .map(|(name, field)| {
            let field = json!({ "type": field.kind.name(), "description": field.about });
            (name.clone(), field)
        })
        .collect();
    let required: Vec<&String> = tool
        .takes
        .iter()
        .filter(|(_, field)| !field.optional)
        .map(|(name, _)| name)
        .collect();
    json!({
        "name": tool.name,
        "description": tool.about,
        "inputSchema": { "type": "object", "properties": properties, "required": required },
        "annotations": { "readOnlyHint": tool.reads },
    })
}

/// Calls a tool of a mod's, for the agent of the chat `who`, and waits for
/// what it says.
fn call(
    windows: &Windows,
    who: &str,
    (name, tool): (String, String),
    args: &Value,
) -> Result<String, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    presence::may_act(who)?;
    let given = moonframe_providers::from_json(args).map_err(|error| error.to_string())?;
    let of = name.clone();
    let (found, window) = windows.on(Which::Front, WAIT, move |app, _, _| {
        app.agent_tool(&of, &tool)
    })?;
    if found.asks {
        asked(windows, window, &name, &found, args)?;
        presence::may_act(who)?;
    } else {
        unasked()?;
    }
    let id = format!("call-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let (tell, told) = mpsc::channel();
    let waiting = Waiting(id.clone());
    locked(&CALLS).insert(id.clone(), Call {
        of: name.clone(),
        tell,
    });
    let (of, who) = (name.clone(), who.to_owned());
    windows.on(Which::At(window), WAIT, move |app, _, cx| {
        app.call_for_agent(&who, (&of, &found), (given, &id), found.asks, cx)
    })?;
    let told = told
        .recv_timeout(ANSWERS)
        .unwrap_or_else(|_| Err(format!("`{name}` did not answer in time")));
    drop(waiting);
    told
}

/// Forgets a call, answered or not, as its agent stops waiting.
struct Waiting(String);

impl Drop for Waiting {
    fn drop(&mut self) {
        locked(&CALLS).remove(&self.0);
    }
}

/// The user's yes to `tool` with `args`: an error without one.
fn asked(
    windows: &Windows,
    window: Chosen,
    name: &str,
    tool: &AgentTool,
    args: &Value,
) -> Result<(), String> {
    let question = format!("Let the agent use {} of the plugin {name}?", tool.name);
    let mut with: Vec<String> = Vec::new();
    for (key, value) in args.as_object().into_iter().flatten() {
        let value = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned);
        with.push(format!("{key}: {value}"));
    }
    let with = (!with.is_empty()).then(|| with.join("\n"));
    let about: String = tool.about.chars().take(MAX_QUESTION).collect();
    confirmed(windows, window, &question, &about, with.as_deref())
}

/// Passes on what the mod `from` answers: only to a call of its own, still
/// waited for.
pub(crate) fn answered(from: &str, answer: ToolAnswer) {
    let calls = locked(&CALLS);
    let Some(call) = calls.get(&answer.call).filter(|call| call.of == from) else {
        tracing::debug!("{from}: nobody waits for its answer to {}", answer.call);
        return;
    };
    let _ = call.tell.send(answer.told);
}

/// Keeps what the mod `from` tells new chats from now on; none forgets it.
/// The mods of its plugin, `beside`, share one mod's length.
pub(crate) fn brief(from: &str, beside: &[&str], text: Option<String>) -> Result<(), String> {
    let mut briefs = locked(&BRIEFS);
    let Some(text) = text else {
        briefs.remove(from);
        return Ok(());
    };
    let others = beside.iter().filter(|other| **other != from);
    let told: usize = others
        .filter_map(|other| briefs.get(*other))
        .map(|text| text.chars().count())
        .sum();
    if told + text.chars().count() > MAX_BRIEF {
        return Err(format!(
            "the mods of a plugin tell new chats up to {MAX_BRIEF} characters together"
        ));
    }
    briefs.insert(from.to_owned(), text);
    Ok(())
}

/// Notes the tools mods give now: none taken by a chat that was offered
/// others.
pub(crate) fn offered(tools: Vec<AgentTools>) {
    static LAST: Mutex<Option<Vec<AgentTools>>> = Mutex::new(None);
    let mut last = locked(&LAST);
    if last.as_ref() != Some(&tools) {
        *last = Some(tools);
        moonframe_providers::mcp::changed();
    }
}

/// Forgets what mods that are gone, or may no longer, told new chats.
pub(crate) fn keep_briefs(may: impl Fn(&str) -> bool) {
    locked(&BRIEFS).retain(|name, _| may(name));
}

/// What a new chat is told by plugins, each under its name.
pub(crate) fn briefs() -> Option<String> {
    let briefs = locked(&BRIEFS);
    let told: Vec<String> = briefs
        .iter()
        .map(|(name, text)| format!("# From the plugin {name}\n{text}"))
        .collect();
    (!told.is_empty()).then(|| told.join("\n\n"))
}

/// `moonframe mcp plugin --mod NAME --socket PATH [--window NAME --pass-file
/// FILE]`: the server of the mod `name`'s tools, as they are when it starts,
/// until `input` ends.
pub(crate) fn serve(
    path: &Path,
    name: &str,
    (window, pass): (&str, &str),
    input: impl BufRead,
    output: impl Write,
) -> std::io::Result<()> {
    let ask = |mut line: Value| -> Result<Value, String> {
        line["mod"] = json!(name);
        line["by"] = json!(window);
        line["pass"] = json!(pass);
        let told =
            socket::ask(path, &line.to_string()).map_err(|_| "the app is not open".to_owned())?;
        let told: Value =
            serde_json::from_str(&told).map_err(|_| "the app gave no answer".to_owned())?;
        match told["error"].as_str() {
            Some(error) => Err(error.to_owned()),
            None => Ok(told),
        }
    };
    let tools = ask(json!({ "plugin": "tools" })).map_err(std::io::Error::other)?;
    let server = Server {
        name,
        version: env!("CARGO_PKG_VERSION"),
        tools: tools["tools"].clone(),
    };
    server.serve(input, output, |tool, args| {
        let told = ask(json!({ "plugin": "call", "tool": tool, "args": args }))?;
        let text = told["text"].as_str();
        text.map(str::to_owned)
            .ok_or_else(|| "the app gave no answer".to_owned())
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        moonframe_core::{AgentToolField, AgentToolKind},
    };

    #[test]
    fn a_tool_is_listed_with_what_it_takes() {
        let field = |kind, optional| AgentToolField {
            about: "What.".to_owned(),
            kind,
            optional,
        };
        let tool = listed(&AgentTool {
            name: "recall".to_owned(),
            about: "Looks it up.".to_owned(),
            takes: BTreeMap::from([
                ("query".to_owned(), field(AgentToolKind::Text, false)),
                ("most".to_owned(), field(AgentToolKind::Number, true)),
            ]),
            reads: true,
            asks: false,
        });
        let schema = &tool["inputSchema"];
        assert_eq!(schema["required"], json!(["query"]));
        assert_eq!(schema["properties"]["most"]["type"], "number");
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert!(moonframe_providers::mcp::bare_lists(&tool).is_empty());
    }

    #[test]
    fn only_the_mod_that_was_called_answers() {
        let (tell, told) = mpsc::channel();
        let id = "test-call".to_owned();
        let waiting = Waiting(id.clone());
        locked(&CALLS).insert(id.clone(), Call {
            of: "brain".to_owned(),
            tell,
        });
        let say = |from: &str, text: &str| {
            answered(from, ToolAnswer {
                call: id.clone(),
                told: Ok(text.to_owned()),
            });
        };
        say("other", "Coffee.");
        say("brain", "Tea.");
        assert_eq!(told.try_iter().collect::<Vec<_>>(), [Ok("Tea.".to_owned())]);
        drop(waiting);
        say("brain", "Late.");
        assert!(told.try_recv().is_err());
    }

    #[test]
    fn new_chats_hear_each_plugin_until_it_is_gone() {
        brief("brain", &[], Some("Likes tea.".to_owned())).unwrap();
        brief("crew", &[], Some("Be kind.".to_owned())).unwrap();
        let told = briefs().unwrap();
        assert!(
            told.contains("# From the plugin brain\nLikes tea."),
            "{told}"
        );
        keep_briefs(|name| name == "crew");
        assert!(!briefs().unwrap().contains("brain"));
        brief("crew", &[], None).unwrap();
        assert_eq!(briefs(), None);

        // The mods of one plugin share its length; saying it again is no more.
        let beside = ["one", "two"];
        let long = || Some("a".repeat(MAX_BRIEF - 10));
        brief("one", &beside, long()).unwrap();
        brief("one", &beside, long()).unwrap();
        assert!(
            brief("two", &beside, long())
                .unwrap_err()
                .contains("together")
        );
        brief("two", &beside, Some("Short.".to_owned())).unwrap();
        brief("else", &["else"], long()).unwrap();
        keep_briefs(|_| false);
    }

    #[test]
    fn a_line_of_the_app_s_own_server_is_not_a_plugin_s() {
        let windows = Windows::default();
        let line = json!({ "tool": "look", "args": {} }).to_string();
        assert!(answer(&windows, &line, || Ok("k")).is_none());
        let line = json!({ "plugin": "tools", "mod": "brain", "by": "window-1" }).to_string();
        assert!(answer(&windows, &line, || Ok("k")).unwrap().is_err());
    }
}
