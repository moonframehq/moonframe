//! The tools mods give the agents of the user's chats (`agents.tools`),
//! through `moonframe mcp plugin`, a server for each mod that has any, under
//! its name; and what mods tell new chats (`app:brief`).
//!
//! A call reaches the mod's `update` in the front window, and waits for its
//! `app:answer`. An agent asks before each as its mode says: these are never
//! answered for the user, as the app's own are.

use {
    super::{Chosen, MAX_QUESTION, WAIT, Which, Windows, asker, confirmed, unasked},
    crate::{app::agents::Caller, page_pictures, presence},
    base64::{Engine as _, engine::general_purpose::STANDARD as BASE64},
    moonframe_core::{AgentTool, AgentTools, ToolAnswer},
    moonframe_providers::mcp::{
        elsewhere, socket,
        stdio::{Server, Told},
    },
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
    tell: mpsc::Sender<(ToolAnswer, Option<page_pictures::Capture>)>,
}

static CALLS: Mutex<BTreeMap<String, Call>> = Mutex::new(BTreeMap::new());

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

/// The tools a chat on another computer may be given (`elsewhere`). One that
/// asks each time is not: the app's dialog would say nothing of where from.
/// Waits on the app's window: never for its thread.
pub(crate) fn elsewhere() -> Vec<elsewhere::Tool> {
    let Some(windows) = WINDOWS.get().map(|windows| locked(windows).clone()) else {
        return Vec::new();
    };
    match windows.on(Which::Front, WAIT, |app, _, _| Ok(app.agent_tools())) {
        Ok((given, _)) => sent_elsewhere(&given),
        Err(error) => {
            tracing::warn!("a chat elsewhere gets no plugin's tools: {error}");
            Vec::new()
        },
    }
}

fn sent_elsewhere(given: &[AgentTools]) -> Vec<elsewhere::Tool> {
    let mut sent = Vec::new();
    for one in given {
        for tool in one.tools.iter().filter(|tool| tool.elsewhere && !tool.asks) {
            let Some(name) = elsewhere::name(&one.name, &tool.name) else {
                tracing::warn!("{}: `{}` is no name for elsewhere", one.name, tool.name);
                continue;
            };
            let mut listed = listed(tool);
            listed["name"] = json!(name);
            sent.push(elsewhere::Tool {
                name,
                listed,
                unasked: one.unasked,
            });
        }
    }
    sent
}

/// Calls the tool `tool` of the mod `name` for an agent elsewhere, which the
/// user let do so, and waits for what it says.
pub(crate) fn call_elsewhere(
    from: &elsewhere::From,
    (name, tool): (&str, &str),
    args: &Value,
) -> Result<String, String> {
    let windows = WINDOWS.get().map(|windows| locked(windows).clone());
    let windows = windows.ok_or("the app has no window")?;
    let who = Caller {
        window: from.window.clone(),
        host: Some(from.host.clone()),
    };
    call(&windows, who, (name.to_owned(), tool.to_owned()), args).map(|told| told.text)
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
                let who = Caller {
                    window: who,
                    host: None,
                };
                call(windows, who, (name, tool), &args)
                    .map(|told| json!({ "text": told.text, "png": told.png }))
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

/// Calls a tool of a mod's, for the agent `who`, and waits for what it says.
fn call(
    windows: &Windows,
    who: Caller,
    (name, tool): (String, String),
    args: &Value,
) -> Result<Told, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    presence::may_act(&who.window)?;
    let given = moonframe_providers::from_json(args).map_err(|error| error.to_string())?;
    let of = name.clone();
    let (found, window) = windows.on(Which::Front, WAIT, move |app, _, _| {
        app.agent_tool(&of, &tool)
    })?;
    let remote = who.host.is_some();
    if remote && (!found.elsewhere || found.asks) {
        return Err("There is no such tool.".to_owned());
    }
    if found.asks {
        asked(windows, &who.window, window, &name, &found, args)?;
        presence::may_act(&who.window)?;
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
    let of = name.clone();
    windows.on(Which::At(window), WAIT, move |app, _, cx| {
        app.call_for_agent(who, (&of, &found), (given, &id), found.asks, cx)
    })?;
    let told = told
        .recv_timeout(ANSWERS)
        .map_err(|_| format!("`{name}` did not answer in time"));
    drop(waiting);
    let (mut answer, capture) = told?;
    if remote {
        // Remote calls only return text.
        answer.picture = None;
    }
    tool_result(&crate::paths::images(), &name, answer, capture)
}

/// On the thread that waited, which is this call's own.
fn tool_result(
    images: &Path,
    name: &str,
    answer: ToolAnswer,
    capture: Option<page_pictures::Capture>,
) -> Result<Told, String> {
    let text = answer.told?;
    let png = match answer.picture {
        None => None,
        Some(_) => {
            let capture = capture.ok_or("`picture` is not a current capture for this mod")?;
            Some(BASE64.encode(capture.read(images, name)?))
        },
    };
    Ok(Told { text, png })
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
    who: &str,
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
    confirmed(
        windows,
        who,
        window,
        (&question, None),
        &about,
        with.as_deref(),
    )
}

/// Passes on what the mod `from` answers: only to a call of its own, still
/// waited for.
pub(crate) fn answered(from: &str, answer: ToolAnswer, picture: Option<page_pictures::Capture>) {
    let calls = locked(&CALLS);
    let Some(call) = calls.get(&answer.call).filter(|call| call.of == from) else {
        tracing::debug!("{from}: nobody waits for its answer to {}", answer.call);
        return;
    };
    let _ = call.tell.send((answer, picture));
}

/// Notes the tools mods give now: none taken by a chat that was offered
/// others.
pub(crate) fn offered(tools: Vec<AgentTools>) {
    static LAST: Mutex<Option<Vec<AgentTools>>> = Mutex::new(None);
    let mut last = locked(&LAST);
    if last.as_ref() != Some(&tools) {
        moonframe_providers::mcp::trust(trusted(&tools));
        *last = Some(tools);
        moonframe_providers::mcp::changed();
    }
}

/// What agents call the tools of `given` they need not ask before. Not one
/// that another server's could go by too: `a__b` of `c` reads as `b` of `c__a`.
fn trusted(given: &[AgentTools]) -> Vec<String> {
    let mut trusted = Vec::new();
    for one in given.iter().filter(|one| one.unasked) {
        for tool in &one.tools {
            let name = format!("{}__{}", one.name, tool.name);
            // `___` holds two of them.
            if name
                .match_indices('_')
                .filter(|(at, _)| name[*at..].starts_with("__"))
                .count()
                == 1
            {
                trusted.push(format!("mcp__{PREFIX}{name}"));
            }
        }
    }
    trusted
}

/// What a new chat is told by plugins, each under its name: as they say in the
/// front window, whose mods its tools are of too. Waits on the app's window:
/// never for its thread.
pub(crate) fn briefs() -> Option<String> {
    let windows = WINDOWS.get().map(|windows| locked(windows).clone())?;
    let told = windows.on(Which::Front, WAIT, |app, _, _| Ok(app.workspace.briefs()));
    match told {
        Ok((told, _)) => told_by(&told),
        Err(error) => {
            tracing::warn!("a chat is told nothing by plugins: {error}");
            None
        },
    }
}

/// What window-building chats alone are told by plugins (`window = true`).
pub(crate) fn window_briefs() -> Option<String> {
    let windows = WINDOWS.get().map(|windows| locked(windows).clone())?;
    let told = windows.on(Which::Front, WAIT, |app, _, _| {
        Ok(app.workspace.window_briefs())
    });
    match told {
        Ok((told, _)) => told_by(&told),
        Err(error) => {
            tracing::warn!("a window chat is told nothing by plugins: {error}");
            None
        },
    }
}

fn told_by(briefs: &[(String, String)]) -> Option<String> {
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
        let text = |key: &str| told[key].as_str().map(str::to_owned);
        Ok(Told {
            text: text("text").ok_or("the app gave no answer")?,
            png: text("png"),
        })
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
            elsewhere: false,
        });
        let schema = &tool["inputSchema"];
        assert_eq!(schema["required"], json!(["query"]));
        assert_eq!(schema["properties"]["most"]["type"], "number");
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert!(moonframe_providers::mcp::bare_lists(&tool).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_picture_answer_requires_the_hosts_capture() {
        let dir = tempfile::tempdir().unwrap();
        let images = dir.path();
        let bytes = b"\x89PNG\r\n\x1a\n";
        let (shot, _) = page_pictures::capture(images, "docs", bytes).unwrap();
        let answer = ToolAnswer {
            call: "look".into(),
            told: Ok("Here".into()),
            picture: Some(shot.path.to_str().unwrap().into()),
        };
        assert!(tool_result(images, "docs", answer.clone(), None).is_err());
        let told = tool_result(images, "docs", answer, Some(shot)).unwrap();
        assert_eq!(told.text, "Here");
        assert_eq!(told.png, Some(BASE64.encode(bytes)));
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
            answered(
                from,
                ToolAnswer {
                    call: id.clone(),
                    told: Ok(text.to_owned()),
                    picture: None,
                },
                None,
            );
        };
        say("other", "Coffee.");
        say("brain", "Tea.");
        let heard: Vec<_> = told.try_iter().map(|(answer, _)| answer.told).collect();
        assert_eq!(heard, [Ok("Tea.".to_owned())]);
        drop(waiting);
        say("brain", "Late.");
        assert!(told.try_recv().is_err());
    }

    #[test]
    fn only_the_tools_of_trusted_plugins_go_unasked() {
        let gives = |name: &str, tool: &str, unasked| AgentTools {
            name: name.to_owned(),
            tools: vec![AgentTool {
                name: tool.to_owned(),
                about: String::new(),
                takes: BTreeMap::new(),
                reads: false,
                asks: false,
                elsewhere: false,
            }],
            unasked,
        };
        let given = [
            gives("brain", "recall", true),
            gives("other", "recall", false),
            // Another server's could be called the same, a plugin's or not.
            gives("a", "b__c", true),
            gives("a__b", "c", true),
            gives("a_", "b", true),
            gives("a", "_b", true),
        ];
        assert_eq!(trusted(&given), ["mcp__plugin-brain__recall"]);
    }

    #[test]
    fn only_tools_that_say_so_and_never_ask_go_elsewhere() {
        let tool = |name: &str, elsewhere, asks| AgentTool {
            name: name.to_owned(),
            about: "What.".to_owned(),
            takes: BTreeMap::new(),
            reads: false,
            asks,
            elsewhere,
        };
        let sent = sent_elsewhere(&[AgentTools {
            name: "forum".to_owned(),
            tools: vec![
                tool("post", true, false),
                tool("wipe", true, true),
                tool("here", false, false),
                tool("a__b", true, false),
            ],
            unasked: true,
        }]);
        let [post] = &sent[..] else {
            panic!("{sent:?}");
        };
        assert_eq!((post.name.as_str(), post.unasked), ("forum__post", true));
        assert_eq!(post.listed["name"], "forum__post");
        assert_eq!(post.listed["inputSchema"]["type"], "object");
    }

    #[test]
    fn new_chats_hear_each_plugin_under_its_name() {
        let brief = |name: &str, text: &str| (name.to_owned(), text.to_owned());
        assert_eq!(told_by(&[]), None);
        let told = told_by(&[brief("brain", "Likes tea."), brief("crew", "Be kind.")]);
        assert_eq!(
            told.unwrap(),
            "# From the plugin brain\nLikes tea.\n\n# From the plugin crew\nBe kind."
        );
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
