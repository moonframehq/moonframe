//! The `tools` provider: `app.tools`, the tools of the user's MCP servers,
//! to call from the launcher. The servers are the ones set up in Sheprd,
//! reached through its gateway (`sheprd mcp gateway`), which keeps their
//! sign-ins; provider.toml's `command` names another MCP server program.
//!
//! Messages, from the shell only:
//! - `{ shown = true }`: the launcher came up; connects, unless it is
//! - `{ query = "bug" }` looks for tools; connects too
//! - `{ call = "linear__search", typed = { query = "bug" } }` runs a tool
//! - `{ cancel = true }` drops the call, running or done
//!
//! `app.tools` is `{ state, error?, query, tools, call? }`: `tools` are the
//! first few `query` found, as servers may have thousands; `state` is `"off"`,
//! `"starting"`, `"ready"` or `"failed"`, and `error` stays until the tools
//! are listed; `call` is `{ name, state, field?, text }`, its state
//! `"running"`, `"done"`, `"failed"`, or `"refused"` when `field` holds what
//! the tool does not take. All of it is private: Moonframe keeps it from
//! plugins.

// keep-sorted start
mod client;
mod tool;
// keep-sorted end

use {
    client::Client,
    moonframe::{Data, Handle, Native, to_json},
    serde_json::{Map, Value, json},
    std::{
        path::PathBuf,
        time::{Duration, Instant},
    },
    tool::Listed,
};

/// Where Sheprd's command may be: an installed app's on a Mac, else in `PATH`.
/// The agent looks there too (`app/providers/acp/provider.toml`).
const SHEPRD: [&str; 3] = [
    "/Applications/Sheprd.app/Contents/MacOS/sheprd",
    "~/Applications/Sheprd.app/Contents/MacOS/sheprd",
    "sheprd",
];
/// How long a tool may take.
const PATIENCE: Duration = Duration::from_secs(120);
/// How long the servers may take to connect and list their tools: one that
/// `npx` first downloads needs a while.
const CONNECT: Duration = Duration::from_secs(60);
/// How long after a failure the launcher coming up tries again.
const AGAIN: Duration = Duration::from_secs(10);
/// Characters of an answer shown and copied.
const LONGEST: usize = 20_000;
/// Tools a search finds.
const FOUND: usize = 4;

#[derive(Default)]
pub(crate) struct Tools {
    client: Option<Client>,
    ready: bool,
    error: Option<String>,
    failed: Option<Instant>,
    listed: Vec<Listed>,
    /// The pages of a list still coming, and the request for the next.
    pages: Vec<Value>,
    listing: Option<u64>,
    /// Since when an answer to connecting or listing is waited for.
    waiting: Option<Instant>,
    call: Option<Call>,
    /// What was last looked for, and what was last published.
    query: String,
    shared: Value,
}

struct Call {
    name: String,
    /// The request, while it runs.
    request: Option<(u64, Instant)>,
    failed: bool,
    /// The field to type again: the tool was not called.
    refused: Option<String>,
    text: String,
}

impl Native for Tools {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.share(host);
        Ok(())
    }

    /// Only to give up on an answer: all else wakes it.
    fn needs_tick(&self) -> bool {
        self.waiting.is_some() || self.calling()
    }

    fn tick(&mut self, host: &Handle) {
        let mut changed = self.read();
        if let Some(call) = &mut self.call
            && let Some((id, _)) = call
                .request
                .take_if(|(_, began)| began.elapsed() > PATIENCE)
        {
            call.failed = true;
            "It took more than two minutes.".clone_into(&mut call.text);
            self.forget(id);
            self.waited();
            changed = true;
        }
        // One busy with a call may list its tools after it.
        if !self.calling() && self.waiting.is_some_and(|since| since.elapsed() > CONNECT) {
            self.fail("The MCP servers did not answer.".to_owned());
            changed = true;
        }
        if changed {
            self.share(host);
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        // Only the launcher itself runs a tool, once the user saw with what.
        if from != "shell" {
            return;
        }
        let message = to_json(&message);
        if message["shown"].is_boolean() {
            self.connect(host);
        } else if let Some(query) = message["query"].as_str() {
            query.clone_into(&mut self.query);
            self.connect(host);
        } else if let Some(name) = message["call"].as_str() {
            self.run(name, message["typed"].as_object());
        } else if message["cancel"].is_boolean() {
            self.cancel();
        }
        self.share(host);
    }
}

impl Tools {
    fn calling(&self) -> bool {
        let call = self.call.as_ref();
        call.is_some_and(|call| call.request.is_some())
    }

    /// A call ended, which a list may have waited for: its time starts now.
    fn waited(&mut self) {
        self.waiting = self.waiting.map(|_| Instant::now());
    }

    fn connect(&mut self, host: &Handle) {
        if self.client.is_some() || self.failed.is_some_and(|at| at.elapsed() < AGAIN) {
            return;
        }
        let Some((program, args)) = command(&to_json(host.settings())) else {
            // Nothing to connect to, which is not a problem.
            return;
        };
        let waker = host.clone();
        match Client::start(&program, &args, move || waker.wake()) {
            Ok(mut client) => {
                self.waiting = Some(Instant::now());
                // The first answer, whose id is 1.
                client.ask(
                    "initialize",
                    &json!({
                        "protocolVersion": "2025-06-18",
                        "capabilities": {},
                        "clientInfo": { "name": "mooncast", "version": env!("CARGO_PKG_VERSION") },
                    }),
                );
                self.client = Some(client);
            },
            Err(error) => self.fail(error),
        }
    }

    fn fail(&mut self, error: String) {
        tracing::warn!("tools: {error}");
        if let Some(call) = self.call.as_mut().filter(|call| call.request.is_some()) {
            call.request = None;
            call.failed = true;
            call.text.clone_from(&error);
        }
        (self.client, self.ready) = (None, false);
        (self.listing, self.waiting) = (None, None);
        (self.error, self.failed) = (Some(error), Some(Instant::now()));
        self.listed.clear();
    }

    /// Reads what came; whether anything changed.
    fn read(&mut self) -> bool {
        let mut changed = false;
        loop {
            let Some(client) = &self.client else {
                return changed;
            };
            match client.next() {
                Ok(Some(message)) => self.hear(&message),
                Ok(None) => return changed,
                Err(()) => self.fail("The MCP servers' connection ended.".to_owned()),
            }
            changed = true;
        }
    }

    fn hear(&mut self, message: &Value) {
        let Some(client) = &mut self.client else {
            return;
        };
        if let Some(method) = message["method"].as_str() {
            if !message["id"].is_null() {
                client.answer(&message["id"], method);
            } else if method == "notifications/tools/list_changed" && self.ready {
                self.list(None);
            }
            return;
        }
        let Some(id) = message["id"].as_u64() else {
            return;
        };
        let result = &message["result"];
        if id == 1 {
            if result.is_null() {
                self.fail(problem(message));
                return;
            }
            client.tell("notifications/initialized", &json!({}));
            self.ready = true;
            self.list(None);
        } else if self.listing == Some(id) {
            if result.is_null() {
                self.fail(problem(message));
                return;
            }
            self.pages
                .extend(result["tools"].as_array().into_iter().flatten().cloned());
            match result["nextCursor"].as_str() {
                Some(next) => self.list(Some(next)),
                None => {
                    (self.listing, self.waiting, self.error) = (None, None, None);
                    let pages = std::mem::take(&mut self.pages);
                    self.listed = pages.into_iter().filter_map(Listed::new).collect();
                },
            }
        } else if let Some(call) = &mut self.call
            && call.request.is_some_and(|(request, _)| request == id)
        {
            call.request = None;
            call.failed = result.is_null() || result["isError"] == true;
            call.text = if result.is_null() {
                problem(message)
            } else {
                said(result)
            };
            self.waited();
        }
    }

    /// Asks for the tools, from the page `cursor` on.
    fn list(&mut self, cursor: Option<&str>) {
        if cursor.is_none() {
            self.pages.clear();
        }
        let params = cursor.map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
        self.listing = self
            .client
            .as_mut()
            .map(|client| client.ask("tools/list", &params));
        self.waiting = Some(Instant::now());
    }

    fn run(&mut self, name: &str, typed: Option<&Map<String, Value>>) {
        // One at a time: the last one's answer is dropped.
        self.cancel();
        let failed = |text: String| Call {
            name: name.to_owned(),
            request: None,
            failed: true,
            refused: None,
            text,
        };
        let tool = self
            .listed
            .iter()
            .find(|listed| listed.tool["name"] == name);
        let (Some(tool), Some(client)) = (tool, &mut self.client) else {
            self.call = Some(failed("This tool is no longer there.".to_owned()));
            return;
        };
        self.call = Some(
            match tool::arguments(&tool.tool, typed.unwrap_or(&Map::new())) {
                Ok(arguments) => {
                    let params = json!({ "name": name, "arguments": arguments });
                    let id = client.ask("tools/call", &params);
                    Call {
                        name: name.to_owned(),
                        request: Some((id, Instant::now())),
                        failed: false,
                        refused: None,
                        text: String::new(),
                    }
                },
                Err((field, error)) => Call {
                    refused: Some(field),
                    ..failed(error)
                },
            },
        );
    }

    /// Drops the call, telling the server if it still runs.
    fn cancel(&mut self) {
        if let Some((id, _)) = self.call.take().and_then(|call| call.request) {
            self.forget(id);
            self.waited();
        }
    }

    fn forget(&self, id: u64) {
        if let Some(client) = &self.client {
            client.tell("notifications/cancelled", &json!({ "requestId": id }));
        }
    }

    /// The first tools whose name, or server and name, hold every word of
    /// the query.
    fn found(&self) -> Vec<&Value> {
        if self.query.len() < 2 {
            return Vec::new();
        }
        let query = self.query.to_ascii_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let found = self.listed.iter().filter(|listed| listed.has(&words));
        found.take(FOUND).map(|listed| &listed.shown).collect()
    }

    /// Publishes what changed, if anything did.
    fn share(&mut self, host: &Handle) {
        let now = self.now();
        if now != self.shared {
            host.publish_json(&now);
            self.shared = now;
        }
    }

    fn now(&self) -> Value {
        let state = match (&self.client, &self.error) {
            (Some(_), _) if self.ready => "ready",
            (Some(_), _) => "starting",
            (None, Some(_)) => "failed",
            (None, None) => "off",
        };
        let call = self.call.as_ref().map(|call| {
            let state = match (call.request, call.failed) {
                (Some(_), _) => "running",
                (None, true) if call.refused.is_some() => "refused",
                (None, true) => "failed",
                (None, false) => "done",
            };
            json!({ "name": call.name, "state": state, "field": call.refused, "text": call.text })
        });
        json!({
            // Holds what the tools answered: no plugin gets any of this.
            "private": true,
            "state": state,
            "error": self.error,
            "query": self.query,
            "tools": self.found(),
            "call": call,
        })
    }
}

/// Sheprd's command for all its MCP servers, in this order.
const GATEWAY: [&str; 2] = ["mcp", "gateway"];

/// What to start: `[settings] command`, else Sheprd's gateway if it is here.
fn command(settings: &Value) -> Option<(PathBuf, Vec<String>)> {
    if let Some(words) = settings["command"].as_array() {
        let mut words = words.iter().filter_map(Value::as_str).map(str::to_owned);
        return Some((PathBuf::from(words.next()?), words.collect()));
    }
    let program = moonframe::first_program(SHEPRD)?;
    Some((program, GATEWAY.map(str::to_owned).to_vec()))
}

/// The program `name` in one of the folders of `PATH`.
#[cfg(target_os = "linux")]
pub(crate) fn on_path(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&file))
        .find(|program| program.is_file())
}

/// The words of a tool's answer; what else it holds is named.
fn said(result: &Value) -> String {
    let parts: Vec<String> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .map(
            |part| match (part["text"].as_str(), part["type"].as_str()) {
                (Some(text), _) => text.to_owned(),
                (None, kind) => format!("[{}]", kind.unwrap_or("something else")),
            },
        )
        .collect();
    let text = parts.join("\n\n");
    if text.trim().is_empty() {
        return "Done.".to_owned();
    }
    text.chars().take(LONGEST).collect()
}

fn problem(message: &Value) -> String {
    let said = message["error"]["message"].as_str();
    said.unwrap_or("The server gave no answer.").to_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_reads_as_its_words() {
        let result = json!({ "content": [
            { "type": "text", "text": "Two issues" }, { "type": "image", "data": "AAAA" },
        ]});
        assert_eq!(said(&result), "Two issues\n\n[image]");
        assert_eq!(said(&json!({ "content": [] })), "Done.");
    }

    /// A formatter once sorted the agent's words, and it lost every tool.
    #[test]
    fn the_agent_starts_the_same_gateway() {
        // However it is laid out over lines.
        let plain = |text: &str| text.split_whitespace().collect::<String>();
        let provider = plain(include_str!("../app/providers/acp/provider.toml"));
        let provider = provider.replace(",]", "]");
        for list in [format!("{GATEWAY:?}"), format!("{SHEPRD:?}")] {
            assert!(provider.contains(&plain(&list)), "{list}");
        }
    }

    #[test]
    fn the_settings_command_comes_first() {
        let found = command(&json!({ "command": ["/bin/server", "--stdio"] }));
        assert_eq!(
            found,
            Some((PathBuf::from("/bin/server"), vec!["--stdio".to_owned()]))
        );
        assert_eq!(command(&json!({ "command": [] })), None);
    }

    /// Connected to no real server: `hear` gets what one would have said.
    #[cfg(unix)]
    fn connected() -> Tools {
        let mut client = Client::start(std::path::Path::new("/bin/cat"), &[], || {}).unwrap();
        client.ask("initialize", &json!({}));
        let mut tools = Tools {
            client: Some(client),
            waiting: Some(Instant::now()),
            ..Tools::default()
        };
        tools.hear(&json!({ "id": 1, "result": {} }));
        assert!(tools.ready && tools.needs_tick());
        tools
    }

    #[cfg(unix)]
    #[test]
    fn a_list_that_comes_is_waited_for_no_more() {
        let mut tools = connected();
        tools.hear(&json!({ "id": 2, "result": { "tools": [{ "name": "a__b" }] } }));
        assert_eq!(tools.listed.len(), 1);
        assert!(!tools.needs_tick() && tools.error.is_none());
    }

    #[cfg(unix)]
    fn size(value: &Value) -> usize {
        1 + match value {
            Value::Array(all) => all.iter().map(size).sum(),
            Value::Object(all) => all.values().map(size).sum(),
            _ => 0,
        }
    }

    /// Moonframe takes no update of more than 10,000 values.
    #[cfg(unix)]
    #[test]
    fn one_of_thousands_of_tools_is_found() {
        let mut tools = connected();
        let field = |at: usize| (format!("f{at}"), json!({ "enum": vec!["x"; 30] }));
        let schema = json!({
            "properties": (0..tool::FIELDS).map(field).collect::<Map<_, _>>(),
            "required": (0..tool::FIELDS).map(|at| format!("f{at}")).collect::<Vec<_>>(),
        });
        let all: Vec<Value> = (0..3000)
            .map(|at| json!({ "name": format!("a__find_{at}"), "inputSchema": schema }))
            .collect();
        tools.hear(&json!({ "id": 2, "result": { "tools": all } }));
        "FIND a".clone_into(&mut tools.query);
        assert_eq!(tools.found().len(), FOUND);
        assert!(size(&tools.now()) < 10_000);
        "find 2999".clone_into(&mut tools.query);
        assert_eq!(tools.found()[0]["name"], "a__find_2999");
    }

    #[cfg(unix)]
    #[test]
    fn a_value_of_the_wrong_kind_names_its_field() {
        let mut tools = connected();
        let schema = json!({ "properties": { "n": { "type": "integer" } }, "required": ["n"] });
        let all = json!([{ "name": "a__b", "inputSchema": schema }]);
        tools.hear(&json!({ "id": 2, "result": { "tools": all } }));
        tools.run("a__b", json!({ "n": "three" }).as_object());
        let call = &tools.now()["call"];
        assert_eq!(
            (&call["state"], &call["field"]),
            (&json!("refused"), &json!("n"))
        );
        assert!(!tools.needs_tick());
    }

    /// The server may only get to the list once the call is gone.
    #[cfg(unix)]
    #[test]
    fn a_cancelled_call_gives_the_list_its_time_again() {
        let mut tools = connected();
        let long_ago = Instant::now().checked_sub(CONNECT * 2).unwrap();
        tools.waiting = Some(long_ago);
        tools.call = Some(Call {
            name: "a__b".to_owned(),
            request: Some((3, long_ago)),
            failed: false,
            refused: None,
            text: String::new(),
        });
        tools.cancel();
        assert!(!tools.calling());
        assert!(tools.waiting.unwrap().elapsed() < CONNECT);
    }

    #[cfg(unix)]
    #[test]
    fn a_list_refused_is_a_failure_to_try_again() {
        let mut tools = connected();
        tools.hear(&json!({ "id": 2, "error": { "message": "signed out" } }));
        assert!(tools.client.is_none() && !tools.needs_tick());
        assert_eq!(tools.error.as_deref(), Some("signed out"));
    }
}
