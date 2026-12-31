//! The app as its own agents manage it: what mods offer them (`agents` in a
//! `mod { ... }`), through `moonframe mcp app`, an MCP server each agent
//! session is given.
//!
//! - `look`: what each mod offers and tells, or one mod's view as roles and
//!   names, each element with a `ref`;
//! - `act`: a click, typing, a key or a choice in such a view;
//! - `point`: its pointer goes to an element, which glows, for the user to
//!   see where it is; nothing is done to it;
//! - `appear`: the name, color and cursor it shows itself with;
//! - `run`: a mod's command. One that `asks` waits for the user's yes in a
//!   dialog of the app's own, which says what it is about, however much the
//!   agent may do unasked.
//!
//! An act shows before it happens: see `presence`. A control may ask the
//! user first (`asks`), as a command does; in the shell, which holds the
//! answers to agents' questions, all do but those that say otherwise.
//!
//! An agent asks before each tool as its mode says; the chat provider's
//! `builds` spares the user that. The server is a program of the agent's, so
//! it asks the running app over a socket. A mod that offers nothing is out of
//! reach, whatever is asked.
//!
//! The app's plugins are managed the same way, by the host: see [`plugins`].

// keep-sorted start
mod dialog;
#[cfg(feature = "chat")]
mod helpers;
pub(crate) mod plugins;
mod point;
#[cfg(feature = "connections")]
mod settings;
pub(crate) mod tools;
// keep-sorted end

use {
    crate::{
        app::{Chosen, Which, Windows},
        paths::{self, Folders},
        presence,
    },
    gpui_kit::{App as GpuiApp, PromptLevel, Window},
    moonframe_core::{AgentOffer, AgentView, Data, SHELL, ViewAct, agent_mod},
    moonframe_providers::mcp::{
        pass::{pass, secret, write_private},
        socket::{self, Listening},
        stdio::Server,
    },
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        fmt::Write as _,
        io::{BufRead, Write},
        path::{Path, PathBuf},
        sync::{
            Mutex, OnceLock, PoisonError,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    },
};

/// The server's name, which prefixes its tools' in an agent's questions.
pub(crate) const SERVER: &str = "moonframe-app";
/// How long the window has for each step of a call.
const WAIT: Duration = Duration::from_secs(5);
/// How long the user has to answer, and how long after a no they are left
/// alone.
const ANSWERS: Duration = Duration::from_secs(10 * 60);
const AGAIN: Duration = Duration::from_secs(10);
/// Most characters of a question.
const MAX_QUESTION: usize = 300;
/// Most bytes of what one mod tells.
const MAX_TOLD: usize = 32 * 1024;

/// How long a frame may take to draw an element an agent goes to: a hidden
/// window draws none.
const DRAWN: Duration = Duration::from_millis(500);
/// How long an act shows before it is done, and once [`FEW`] came one within
/// [`IN_A_ROW`] of the other.
const SHOWS: Duration = Duration::from_millis(420);
const QUICK: Duration = Duration::from_millis(300);
const FEW: u32 = 5;
const IN_A_ROW: Duration = Duration::from_secs(8);

/// Kept for the life of the app; the next launch takes its name over.
static LISTENING: Mutex<Option<Listening>> = Mutex::new(None);

/// Where this app's agents ask it: the same at every launch, as chats, and
/// the tools in them, outlive the app.
pub(crate) fn address() -> PathBuf {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    paths::user_folder().or_else(paths::user).hash(&mut hasher);
    moonframe_providers::profile().hash(&mut hasher);
    socket::address(&format!("app-{:016x}.sock", hasher.finish()))
}

/// The app's secret, which passes are made from: the same at each launch, as
/// chats outlive the app. Read once, never on the window's thread.
fn key() -> Result<&'static str, String> {
    static KEY: OnceLock<String> = OnceLock::new();
    if let Some(key) = KEY.get() {
        return Ok(key);
    }
    let name = address().with_extension("key");
    let name = name.file_name().ok_or("no name for the app's key")?;
    let read = secret(&paths::state_dir().join(name))?;
    Ok(KEY.get_or_init(|| read))
}

/// The server, as ACP lists one; `exe` is this program. For the agent of the
/// chat that writes `window`, it names the file its pass is in, never the
/// pass, as any process can list the arguments. With no window it speaks for
/// no chat, and is held while any is.
pub(crate) fn server(exe: &Path, window: Option<&str>) -> Option<Value> {
    let path = address();
    let mut args = vec![json!("mcp"), json!("app"), json!("--socket"), json!(path)];
    if let Some(window) = window {
        let file = path.with_extension(format!("{}.pass", pass("file", window)));
        let written = key().and_then(|key| {
            write_private(&file, &pass(key, window)).map_err(|error| error.to_string())
        });
        if let Err(error) = written {
            tracing::warn!("{window}'s agent cannot say whose it is: {error}");
            return None;
        }
        args.extend([
            json!("--window"),
            json!(window),
            json!("--pass-file"),
            json!(file),
        ]);
    }
    Some(json!({ "name": SERVER, "command": exe, "args": args, "env": [] }))
}

/// Answers agents from now on, on threads of its own. Another run of the
/// same app that answers them already keeps doing so, such as the one the
/// user has open while a variant or a picture of it is drawn.
pub(crate) fn listen(windows: Windows, folders: &Folders) {
    tools::reach(&windows);
    let drawn = windows.clone();
    moonframe_providers::mcp::offer_look(Box::new(move |name| {
        let (which, name) = (Which::Drawing(name.to_owned()), name.to_owned());
        let (text, _) = drawn.on(which, WAIT, move |app, _, cx| app.look_at(&name, cx))?;
        Ok(text)
    }));
    let folders = folders.clone();
    let start = move || {
        // Before any agent can change it.
        plugins::loaded(&folders);
        if socket::answers(&address()) {
            tracing::info!("another run of this app answers its agents");
            return;
        }
        match socket::serve(&address(), "agents", move |line| {
            answer(&windows, line).to_string()
        }) {
            Ok(listening) => {
                if let Ok(mut kept) = LISTENING.lock() {
                    *kept = Some(listening);
                }
            },
            Err(error) => tracing::warn!("agents cannot manage the app: {error}"),
        }
    };
    if let Err(error) = std::thread::Builder::new()
        .name("agents-start".to_owned())
        .spawn(start)
    {
        tracing::warn!("agents cannot manage the app: {error}");
    }
}

/// One call of a tool, as the server passes it on.
#[derive(Debug, Deserialize)]
#[serde(tag = "tool", content = "args", rename_all = "snake_case")]
enum Asked {
    // keep-sorted start block=yes
    Act(Act),
    Appear(Appear),
    #[cfg(feature = "chat")]
    Helpers(helpers::Proposal),
    Look {
        #[serde(default, rename = "mod")]
        name: Option<String>,
    },
    Point(point::Point),
    Run(Run),
    // keep-sorted end
}

#[derive(Debug, Deserialize)]
struct Act {
    #[serde(rename = "mod")]
    name: String,
    #[serde(rename = "ref")]
    reference: String,
    action: String,
    #[serde(default)]
    value: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Appear {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Run {
    /// The mod whose command it is: the app's own when it names none.
    #[serde(default, rename = "mod")]
    name: Option<String>,
    command: String,
    #[serde(default)]
    value: Option<String>,
}

/// The window of the chat whose agent asks, which its pass proves: empty for
/// one that names none. Pause and Stop go by it.
fn asker(line: &str, key: impl FnOnce() -> Result<&'static str, String>) -> Result<String, String> {
    #[derive(Deserialize)]
    struct By {
        #[serde(default)]
        by: String,
        #[serde(default)]
        pass: String,
    }
    let By { by, pass: shown } = serde_json::from_str(line).map_err(|error| error.to_string())?;
    if !by.is_empty() && shown != pass(key()?, &by) {
        return Err("this chat's tools are from another app; start a new chat".to_owned());
    }
    Ok(by)
}

fn answer(windows: &Windows, line: &str) -> Value {
    if let Some(told) = tools::answer(windows, line, key) {
        return told.unwrap_or_else(|error| json!({ "error": error }));
    }
    match asker(line, key) {
        Ok(who) if who.starts_with("chat:") => json!({ "error": "this chat has no window" }),
        Ok(who) => answer_to(windows, who, line),
        Err(error) => json!({ "error": error }),
    }
}

/// [`answer`], to the agent `who`, as its pass proved.
pub(crate) fn answer_to(windows: &Windows, who: String, line: &str) -> Value {
    let asked = serde_json::from_str::<Asked>(line).map_err(|error| error.to_string());
    let told = asked.and_then(|asked| match asked {
        #[cfg(feature = "chat")]
        Asked::Helpers(proposal) => helpers::propose(windows, &who, proposal),
        Asked::Look { name: None } => offers(windows),
        Asked::Look { name: Some(name) } if name == plugins::NAME => plugins::look(windows),
        #[cfg(feature = "connections")]
        Asked::Look { name: Some(name) } if name == settings::NAME => settings::look(windows),
        #[cfg(feature = "connections")]
        Asked::Act(asked) if asked.name == settings::NAME => settings::act(windows, &who, &asked),
        #[cfg(feature = "connections")]
        Asked::Point(asked) if asked.is_in(settings::NAME) => settings::point(windows, &who, asked),
        Asked::Look { name: Some(name) } => look(windows, Which::Showing(name.clone()), name),
        Asked::Act(asked) => act(windows, &who, asked),
        Asked::Point(asked) => point::point(windows, &who, asked),
        Asked::Appear(asked) => presence::pick(
            &who,
            asked.name.as_deref(),
            asked.color.as_deref(),
            asked.cursor.as_deref(),
        ),
        Asked::Run(asked) if asked.name.as_deref() == Some(plugins::NAME) => {
            plugins::run(windows, &who, &asked.command, asked.value.as_deref())
        },
        Asked::Run(asked) => {
            let of = asked.name.clone();
            let of = of.unwrap_or_else(|| SHELL.to_owned());
            may_act(windows, &who, Which::Front, of).and_then(|()| run(windows, &who, asked))
        },
    });
    match told {
        Ok(text) => json!({ "text": text }),
        Err(error) => json!({ "error": error }),
    }
}

/// What every mod offers, in words.
fn offers(windows: &Windows) -> Result<String, String> {
    let (offers, _) = windows.on(Which::Front, WAIT, |app, _, _| Ok(app.agent_offers()))?;
    let mut parts: Vec<String> = offers.iter().map(described).collect();
    parts.extend(plugins::offer(windows));
    #[cfg(feature = "connections")]
    parts.extend(settings::offer(windows));
    if parts.is_empty() {
        return Ok("This app offers agents nothing to manage.".to_owned());
    }
    Ok(parts.join("\n"))
}

fn described(offer: &AgentOffer) -> String {
    let mut text = format!("# {}\n", offer.name);
    text.push_str(match offer.view {
        AgentView::Closed => "",
        AgentView::Point => {
            "Its view: `look` at this mod, then `point` at an element for the user. Only they use it.\n"
        },
        AgentView::Ask if offer.name == SHELL => {
            "Its view (of the shell: the bars, buttons and lists around the windows): `look` at this mod, then `point` at an element for the user, or `act` on it. The app asks the user before most acts; prefer a command below where one does it.\n"
        },
        AgentView::Ask => {
            "Its view: `look` at this mod, then `point` at an element for the user, or `act` on it. The app asks the user before most acts; prefer a command below where one does it.\n"
        },
        AgentView::Open => "Its view: `look` at this mod, then `act` on it, or `point`.\n",
    });
    for command in &offer.commands {
        let _ = write!(text, "- run `{}`", command.name);
        if let Some(value) = &command.value {
            let _ = write!(text, ", value: {value}");
        }
        let _ = write!(text, ". {}", command.about);
        text.push_str(if command.asks {
            " The app asks the user first.\n"
        } else {
            "\n"
        });
    }
    match &offer.tells {
        Ok(Data::Nil) => {},
        Ok(told) => {
            let told = moonframe_providers::to_json(told).to_string();
            if told.len() > MAX_TOLD {
                text.push_str("Now: more than fits here.\n");
            } else {
                let _ = writeln!(text, "Now: {told}");
            }
        },
        Err(error) => {
            let _ = writeln!(text, "It could not tell how it is: {error}");
        },
    }
    text
}

/// The view of the mod `asked`, and what the mod reports wrong.
fn look(windows: &Windows, which: Which, asked: String) -> Result<String, String> {
    let (text, _) = windows.on(which, WAIT, move |app, _, cx| {
        let (name, may) = app.agent_view(&asked)?;
        let tree = app.read_for_agent(&name, &|owner: &str| may.contains(agent_mod(owner)), cx)?;
        let mut text = tree.lines();
        if text.is_empty() {
            text.push_str("There is nothing to use there now.\n");
        }
        for problem in app.view_problems(&tree.owners) {
            let _ = writeln!(text, "Problem: {problem}");
        }
        Ok(text)
    })?;
    Ok(text)
}

/// Waits until the user lets `who` act, whose pill they do that with.
fn may_act(windows: &Windows, who: &str, which: Which, of: String) -> Result<(), String> {
    if presence::is_held(who) {
        let who = who.to_owned();
        // Without a window there is nobody to ask, which the hold says.
        let _ = windows.on(which, WAIT, move |app, _, cx| {
            app.agent_waits(&who, &of, cx);
            Ok(())
        });
    }
    presence::may_act(who)
}

fn act(windows: &Windows, who: &str, asked: Act) -> Result<String, String> {
    let of = asked.name.clone();
    may_act(windows, who, Which::Showing(of.clone()), of)?;
    unasked()?;
    let act = ViewAct::named(&asked.action, asked.value.clone())?;
    let Act {
        name, reference, ..
    } = asked;
    let to = (who.to_owned(), name.clone(), reference.clone(), act.clone());
    let ((plan, seen), window) =
        windows.on(Which::Showing(name.clone()), WAIT, move |app, _, cx| {
            app.agent_goes(&to.0, &to.1, &to.2, &to.3, cx)
        })?;
    if let Err(error) = agreed(windows, window, who, &plan, asked.value.as_deref(), seen) {
        // With the window gone, so is the pointer.
        let _ = windows.on(Which::At(window), WAIT, |app, _, cx| {
            app.agent_rests(cx);
            Ok(())
        });
        return Err(error);
    }
    let (who, of) = (who.to_owned(), name.clone());
    windows.on(Which::At(window), WAIT, move |app, window, cx| {
        app.agent_acts(&who, (&of, &reference, &act), &plan, window, cx)
    })?;
    // In a turn of its own, after what the act set off, which may be that the
    // view or its window went: it was done all the same.
    let after = look(windows, Which::At(window), name);
    Ok(after.unwrap_or_else(|why| format!("Done. Its view can't be read now: {why}")))
}

/// Whether the agent may do what its pointer went to: the user had time to
/// see it, and said yes where that asks.
fn agreed(
    windows: &Windows,
    window: Chosen,
    who: &str,
    plan: &presence::Plan,
    value: Option<&str>,
    seen: Option<mpsc::Receiver<bool>>,
) -> Result<(), String> {
    // Someone watches: time to see where it goes, and to say no.
    if seen.is_some_and(|seen| seen.recv_timeout(DRAWN).unwrap_or(false)) {
        std::thread::sleep(pace(who));
    }
    presence::may_act(who)?;
    if let Some(question) = &plan.asks {
        let about = "It is about to click this in the window.";
        let with = plan.shown(value);
        confirmed(windows, window, question, about, with)?;
        // They may have pressed Stop since.
        presence::may_act(who)?;
    } else {
        unasked()?;
    }
    Ok(())
}

/// How long an act shows before it is done: less once the user has seen a
/// few in a row.
fn pace(who: &str) -> Duration {
    static LAST: Mutex<BTreeMap<String, (Instant, u32)>> = Mutex::new(BTreeMap::new());
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    last.retain(|_, (at, _)| now.saturating_duration_since(*at) < IN_A_ROW);
    let (at, count) = last.entry(who.to_owned()).or_insert((now, 0));
    *at = now;
    *count += 1;
    if *count > FEW {
        QUICK
    } else {
        SHOWS
    }
}

fn run(windows: &Windows, who: &str, asked: Run) -> Result<String, String> {
    let name = asked.name.unwrap_or_else(|| SHELL.to_owned());
    let (command, value) = (asked.command, asked.value);
    let (of, about, with) = (name.clone(), command.clone(), value.clone());
    let (question, window) = windows.on(Which::Front, WAIT, move |app, _, _| {
        Ok(app.agent_question(&of, &about, with.as_deref()))
    })?;
    if let Some((question, about)) = &question {
        confirmed(windows, window, question, about, value.as_deref())?;
        presence::may_act(who)?;
    } else {
        unasked()?;
    }
    let (of, who) = (name.clone(), who.to_owned());
    windows.on(Which::At(window), WAIT, move |app, _, cx| {
        presence::still_may_act(&who)?;
        // The yes is for what was asked: what it is about may have changed
        // since, or the mod itself.
        if app.agent_question(&name, &command, value.as_deref()) != question {
            return Err("that changed while the user was asked: look again".to_owned());
        }
        app.run_for_agent(&name, &command, value.as_deref(), question.is_some(), cx)
    })?;
    let (offers, _) = windows.on(Which::At(window), WAIT, |app, _, _| Ok(app.agent_offers()))?;
    let told = offers.iter().find(|offer| offer.name == of);
    Ok(told.map_or_else(
        || "Done.".to_owned(),
        |offer| format!("Done.\n{}", described(offer)),
    ))
}

/// The user has a question before them.
static ASKING: AtomicBool = AtomicBool::new(false);

struct Asking;

impl Asking {
    fn begin() -> Self {
        ASKING.store(true, Ordering::SeqCst);
        Self
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        ASKING.store(false, Ordering::SeqCst);
    }
}

/// An error while the user answers a question: no other agent changes then
/// what it is about.
fn unasked() -> Result<(), String> {
    if ASKING.load(Ordering::SeqCst) {
        return Err("the user is being asked something: wait for their answer".to_owned());
    }
    Ok(())
}

/// Asks the user `question` over their window, in the system's own dialog.
fn confirmed(
    windows: &Windows,
    window: Chosen,
    question: &str,
    about: &str,
    value: Option<&str>,
) -> Result<(), String> {
    let mut detail = format!("The agent in a chat asks for this. {about}");
    // A mod's words may leave out what the agent passed.
    if let Some(value) = value.filter(|value| !question.contains(value)) {
        let _ = write!(detail, "\n\nWith: {value}");
    }
    // Never a yes to something the user could not read whole.
    let long = question.chars().count() > MAX_QUESTION || detail.chars().count() > 2 * MAX_QUESTION;
    let (question, detail) = (folded(question, 30), folded(&detail, 34));
    answered(windows, window, long, move |window, cx| {
        let answers = &["Yes", "No"];
        let answer = window.prompt(PromptLevel::Warning, &question, Some(&detail), answers, cx);
        async move { answer.await == Ok(0) }
    })
}

/// Waits for the user's answer to what `put` shows over their window: an
/// error unless they say yes, or if it is too `long` to read. One at a time,
/// and not again right after a no, so an agent cannot hold them in a loop of
/// dialogs.
fn answered<A: Future<Output = bool> + 'static>(
    windows: &Windows,
    window: Chosen,
    long: bool,
    put: impl FnOnce(&mut Window, &mut GpuiApp) -> A + Send + 'static,
) -> Result<(), String> {
    static REFUSED: Mutex<Option<Instant>> = Mutex::new(None);
    let Ok(mut refused) = REFUSED.try_lock() else {
        return Err("the user is being asked something else: wait for their answer".to_owned());
    };
    if refused.is_some_and(|at| at.elapsed() < AGAIN) {
        return Err("the user just said no: talk with them first".to_owned());
    }
    if long {
        return Err("too long to show the user: pass something shorter".to_owned());
    }
    let (tell, told) = mpsc::channel();
    let _asking = Asking::begin();
    windows.on(Which::At(window), WAIT, move |_, window, cx| {
        let answer = put(window, cx);
        cx.spawn(async move |_, _| {
            let _ = tell.send(answer.await);
        })
        .detach();
        Ok(())
    })?;
    if told.recv_timeout(ANSWERS).unwrap_or(false) {
        return Ok(());
    }
    *refused = Some(Instant::now());
    Err("the user said no".to_owned())
}

/// `text` in lines of at most `most` characters where the dialog, gpui's own
/// on Linux, would cut a longer one off: nobody agrees to what they can't
/// read. The others wrap it themselves.
fn folded(text: &str, most: usize) -> String {
    if cfg!(target_os = "linux") {
        fold(text, most)
    } else {
        text.to_owned()
    }
}

fn fold(text: &str, most: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let mut now = String::new();
        for word in line.split_whitespace() {
            let mut word: Vec<char> = word.chars().collect();
            let used = now.chars().count();
            if used > 0 && used + 1 + word.len() > most {
                lines.push(std::mem::take(&mut now));
            } else if used > 0 {
                now.push(' ');
            }
            // A word longer than a line, such as an address.
            while word.len() > most {
                lines.push(word.drain(..most).collect());
            }
            now.extend(word);
        }
        lines.push(now);
    }
    lines.join("\n")
}

/// `moonframe mcp app --socket PATH [--window NAME --pass-file FILE]`: the
/// server, for the agent of the chat with that window, whose `pass` it shows,
/// until `input` ends.
pub(crate) fn serve(
    path: &Path,
    window: &str,
    pass: &str,
    input: impl BufRead,
    output: impl Write,
) -> std::io::Result<()> {
    let server = Server {
        name: SERVER,
        version: env!("CARGO_PKG_VERSION"),
        tools: tools_for(window),
    };
    server.serve(input, output, |tool, args| {
        let args = if args.is_null() {
            json!({})
        } else {
            args.clone()
        };
        let line = json!({ "tool": tool, "args": args, "by": window, "pass": pass }).to_string();
        let told = socket::ask(path, &line).map_err(|_| "the app is not open".to_owned())?;
        let told: Value =
            serde_json::from_str(&told).map_err(|_| "the app gave no answer".to_owned())?;
        match (told["text"].as_str(), told["error"].as_str()) {
            (Some(text), _) => Ok(text.to_owned()),
            (_, error) => Err(error.unwrap_or("the app gave no answer").to_owned()),
        }
    })
}

fn tools_for(window: &str) -> Value {
    #[cfg(feature = "chat")]
    if helpers::local(window)
        && let Value::Array(mut tools) = tools()
    {
        tools.push(helpers::schema());
        return Value::Array(tools);
    }
    let _ = window;
    tools()
}

fn tools() -> Value {
    let text = |about: &str| json!({ "type": "string", "description": about });
    let command = json!({
        "type": "object",
        "properties": {
            "command": text("Its name, as `look` lists it"),
            "value": text("What the command takes, when it says it takes something"),
            "mod": text("The mod whose command it is; the app's own when left out"),
        },
        "required": ["command"],
    });
    json!([
        {
            "name": "look",
            "description": "What you can manage in the desktop app you run in, when the user asks for something in the app itself (its chats, panels, plugins, or the window beside you) or you want to see what they see. Without `mod`: each part of the app that lets you, its commands, and how it is now. With `mod`: what that part shows, one element a line, each with a [ref] for `act`.",
            "inputSchema": { "type": "object", "properties": { "mod": text("The part to look at, as the list names it") } },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "act",
            "description": "Do to an element of the app what the user would: click it, fill a field, press a key on it, or select an option by its name. The user sees your pointer go there first, and can pause you. Answers with how that part then looks.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mod": text("The part it is in"),
                    "ref": text("The element's [ref], from `look`"),
                    "action": { "type": "string", "enum": ["click", "fill", "press", "select"] },
                    "value": text("The text to fill, the key to press (`enter`, `cmd-k`), or the option to select"),
                },
                "required": ["mod", "ref", "action"],
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": false },
        },
        point::schema(),
        {
            "name": "appear",
            "description": "Choose how the user sees you when you use the app: do it once, before your first `act`, if you like. Without it you are `Agent`.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": text("What your pointer is called, at most 24 letters. Never the user's name"),
                    "color": { "type": "string", "enum": presence::COLORS.iter().map(|(name, ..)| *name).collect::<Vec<_>>() },
                    "cursor": { "type": "string", "enum": presence::CURSORS.iter().map(|(name, _)| *name).collect::<Vec<_>>() },
                },
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "run",
            "description": "Run one of the app's commands that `look` lists. For one that deletes, sends or spends the app asks the user itself, so call it only when they asked for it, and the answer may take a while. Answers with how the app then is.",
            "inputSchema": command,
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
        },
    ])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn each_tool_is_one_the_app_answers() {
        for tool in tools().as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            let args = json!({ "mod": "m", "ref": "e0", "action": "click", "command": "c" });
            let line = json!({ "tool": name, "args": args }).to_string();
            assert!(serde_json::from_str::<Asked>(&line).is_ok(), "{name}");
        }
        let look = json!({ "tool": "look", "args": {} }).to_string();
        assert!(serde_json::from_str::<Asked>(&look).is_ok());
    }

    #[test]
    fn an_agent_speaks_for_a_chat_only_with_its_pass() {
        let key = || Ok("secret");
        let line = |by: &str, pass: &str| json!({ "tool": "look", "by": by, "pass": pass });
        let who = |line: Value| asker(&line.to_string(), key);
        let own = pass("secret", "window-1");
        assert_eq!(who(line("window-1", &own)).unwrap(), "window-1");
        assert!(who(line("window-2", &own)).is_err());
        assert!(who(json!({ "tool": "look", "by": "window-2" })).is_err());
        // One that names nobody is nobody, whom any hold holds.
        assert_eq!(who(json!({ "tool": "look" })).unwrap(), "");
        assert!(asker("nonsense", key).is_err());
    }

    #[test]
    fn a_question_is_folded_with_nothing_lost() {
        let text = "weather: web requests to api.open-meteo.com\n\nWith: averyveryverylongword";
        let folded = fold(text, 16);
        assert!(
            folded.lines().all(|line| line.chars().count() <= 16),
            "{folded}"
        );
        let words = |text: &str| text.split_whitespace().collect::<String>();
        assert_eq!(words(&folded), words(text));
        assert_eq!(fold("one two", 16), "one two");
    }

    #[test]
    fn an_offer_says_which_commands_ask_the_user() {
        let command = |name: &str, asks: bool| moonframe_core::AgentCommand {
            name: name.to_owned(),
            about: format!("Does {name}."),
            msg: Data::Nil,
            value: asks.then(|| "which one".to_owned()),
            asks,
        };
        let mut offer = AgentOffer {
            name: SHELL.to_owned(),
            view: AgentView::Ask,
            commands: vec![command("add", false), command("clear", true)],
            tells: Ok(Data::map([("count", 2.into())])),
        };
        let text = described(&offer);
        assert!(text.contains("of the shell"), "{text}");
        assert!(text.contains("asks the user before most acts"), "{text}");
        assert!(text.contains("- run `add`. Does add."), "{text}");
        assert!(
            text.contains(
                "- run `clear`, value: which one. Does clear. The app asks the user first."
            ),
            "{text}"
        );
        assert!(text.contains(r#"Now: {"count":2}"#), "{text}");
        // A page of Settings is not the shell.
        offer.name = "settings-chats".to_owned();
        let text = described(&offer);
        assert!(text.contains("asks the user before most acts"), "{text}");
        assert!(!text.contains("of the shell"), "{text}");
    }
}
