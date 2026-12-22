//! The connection can only suggest an offered minimum for the current row.
//! The window owns captures, previews, the review decision and the inverse.
// keep-sorted start
mod driver;
mod peer;
mod session;
#[cfg(test)]
mod tests;
mod window;
// keep-sorted end

use {
    self::window::{Pick, Window},
    moonframe_core::{Data, SHELL},
    moonframe_providers::{
        Handle, Native, source_files::commit_reviewed, to_json, window_agent::WindowAgent,
    },
    serde_json::{Value, json},
    std::{
        fs, io,
        path::PathBuf,
        sync::{Arc, Mutex, mpsc::SyncSender},
    },
    tempfile::TempDir,
};

const FILE: &str = "mods/explorer/main.luau";
const SOURCE: &str = include_str!("../../../../app/mods/explorer/main.luau");
const MINIMUM: u32 = 240;
const OPTIONS: &[u32] = &[200, 220, 232];

pub fn stage() -> io::Result<TempDir> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for name in ["files", "review"] {
        let path = root.join("providers").join(name);
        fs::create_dir_all(&path)?;
        fs::write(
            path.join("provider.toml"),
            "kind = \"native\"\ninterval = 3600\n",
        )?;
    }
    fs::create_dir_all(root.join("mods/explorer"))?;
    fs::create_dir(root.join("components"))?;
    fs::write(root.join(FILE), SOURCE)?;
    fs::write(
        root.join("components/file-icon.luau"),
        include_str!("../../../../app/components/file-icon.luau"),
    )?;
    fs::write(
        root.join("style.luau"),
        include_str!("../../../../app/style.luau"),
    )?;
    fs::write(
        root.join("main.luau"),
        include_str!("../../../../examples/live-explorer/main.luau"),
    )?;
    Ok(dir)
}

pub struct Files;
impl Native for Files {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        host.publish_json(&json!({
            "root":"Sample project","path":"/sample","available":true,
            "dirs":{
                "":[{"name":"docs","dir":true},{"name":"tests","dir":true},
                     {"name":"main.rs","size":12000},{"name":"keyboard-shortcuts.json","size":8300},
                     {"name":"pending.txt"}],
                "docs":[{"name":"notes.txt","size":728}],
                "tests":[{"name":"case.rs","size":2500}]
            }
        }));
        Ok(())
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, _: &Handle, _: &str, _: Data) {}
}

#[derive(Clone)]
pub struct Review(Arc<Mutex<Worker>>);

struct Worker {
    window: Window,
    root: PathBuf,
    offer: Option<Pick>,
    pending: Option<u64>,
    seq: u64,
    applied: Option<window::Applied>,
    enabled: bool,
    agent_protocol: bool,
    agent_stdio: bool,
    agent_started: bool,
    driver_path: Option<PathBuf>,
    driver_started: bool,
    initial_goal: Option<String>,
    peer: Option<SyncSender<Value>>,
    host: Option<Handle>,
    receipts: Vec<session::AgentReceipt>,
    proposal_count: u64,
}

pub fn connect(root: PathBuf, enabled: bool) -> (WindowAgent, Review) {
    connect_mode(root, enabled, false, false, None, None)
}

#[allow(dead_code)]
pub fn connect_agent(
    root: PathBuf,
    initial_goal: Option<String>,
    driver_path: Option<PathBuf>,
) -> (WindowAgent, Review) {
    connect_mode(root, false, true, true, initial_goal, driver_path)
}

#[cfg(test)]
pub(crate) fn connect_agent_local(
    root: PathBuf,
    initial_goal: Option<String>,
) -> (WindowAgent, Review) {
    connect_mode(root, false, true, false, initial_goal, None)
}

fn connect_mode(
    root: PathBuf,
    enabled: bool,
    agent_protocol: bool,
    agent_stdio: bool,
    initial_goal: Option<String>,
    driver_path: Option<PathBuf>,
) -> (WindowAgent, Review) {
    let (agent, window) = window::connect();
    (
        agent,
        Review(Arc::new(Mutex::new(Worker {
            window,
            root,
            offer: None,
            pending: None,
            seq: 0,
            applied: None,
            enabled,
            agent_protocol,
            agent_stdio,
            agent_started: false,
            driver_path,
            driver_started: false,
            initial_goal,
            peer: None,
            host: None,
            receipts: Vec::new(),
            proposal_count: 0,
        }))),
    )
}

impl Review {
    #[cfg(test)]
    pub(crate) fn handle_agent(&self, input: &Value) -> Value {
        let Ok(mut w) = self.0.lock() else {
            return json!({"error":{"code":"unavailable"}});
        };
        let host = w.host.clone();
        session::handle(&mut w, host.as_ref(), input)
    }

    #[cfg(test)]
    pub(crate) fn disconnect_agent(&self) {
        if let Ok(mut w) = self.0.lock() {
            let host = w.host.clone();
            session::disconnect(&mut w, host.as_ref());
        }
    }
}

impl Native for Review {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let mut w = self.0.lock().map_err(|_| "Review unavailable")?;
        w.host = Some(host.clone());
        if w.enabled && w.peer.is_none() {
            w.peer = Some(peer::start(self, host.clone())?);
        }
        if w.agent_protocol && w.agent_stdio && !w.agent_started {
            session::start(self, host.clone())?;
            w.agent_started = true;
        }
        if !w.driver_started
            && let Some(path) = w.driver_path.clone()
        {
            driver::start(path, host.clone())?;
            w.driver_started = true;
        }
        w.offer = None;
        w.pending = None;
        let mut ready = json!({"phase":"ready"});
        if let Some(goal) = &w.initial_goal {
            ready["initialGoal"] = json!(goal);
        }
        w.publish(host, Ok(ready));
        Ok(())
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, data: Data) {
        if from == SHELL
            && let Ok(mut w) = self.0.lock()
        {
            let reply = w.receive(&to_json(&data));
            w.publish(host, reply);
        }
    }
}

type Reply = Result<Value, String>;

fn explanation(pick: &Pick) -> Value {
    json!({"phase":"explain","name":pick.label,"width":pick.width,
        "minimum":pick.minimum,"shown":pick.shown})
}

impl Worker {
    fn publish(&self, host: &Handle, result: Reply) {
        let mut value = result.unwrap_or_else(|error| json!({"phase":"error","message":error}));
        value["canUndo"] = json!(self.applied.is_some());
        value["connected"] = json!(self.enabled || self.agent_protocol);
        host.publish_json(&value);
    }

    pub(crate) fn supersede_queued(&mut self) {
        for receipt in &mut self.receipts {
            if matches!(receipt.state, session::ReceiptState::Queued) {
                receipt.state = session::ReceiptState::Superseded;
            }
        }
    }

    fn set_receipt_state(&mut self, ticket: u64, next: session::ReceiptState) {
        for receipt in &mut self.receipts {
            if receipt.ticket == ticket && matches!(receipt.state, session::ReceiptState::Queued) {
                receipt.state = next;
                break;
            }
        }
    }

    fn receive(&mut self, msg: &Value) -> Reply {
        let op = msg["op"].as_str().ok_or("Unknown operation")?;
        if op == "preview" {
            return self.preview(msg);
        }
        self.offer = None;
        let ticket = self.pending.take();
        self.seq += 1;
        match op {
            "explain" => {
                self.supersede_queued();
                Ok(explanation(&self.window.inspect(None)?))
            },
            "inspect" => {
                self.supersede_queued();
                let pick = self.window.inspect(None)?;
                let choices = if pick.shown || self.applied.is_some() {
                    vec![]
                } else {
                    OPTIONS
                        .iter()
                        .copied()
                        .filter(|m| *m <= pick.width)
                        .collect()
                };
                let mut answer = json!({"phase":"inspect","name":pick.label,"width":pick.width,
                    "minimum":pick.minimum,"shown":pick.shown,"choices":choices,"request":self.seq});
                if !choices.is_empty()
                    && let Some(peer) = &self.peer
                {
                    let goal = msg["goal"]
                        .as_str()
                        .filter(|s| s.len() <= 512)
                        .ok_or("Shorten the question.")?;
                    let question = peer::question(self.seq, goal, &pick, &choices);
                    answer["sent"] = json!(peer.try_send(question).is_ok());
                }
                if !choices.is_empty() {
                    self.offer = Some(pick);
                }
                Ok(answer)
            },
            "undo" => {
                self.supersede_queued();
                let original = self.applied.as_ref().ok_or("No edit to undo.")?;
                let pick = self.window.inspect(Some(original.pick.target.clone()))?;
                self.prepare(pick, None)
            },
            "reject" | "approve" => {
                let ticket = ticket
                    .filter(|t| msg["ticket"] == *t)
                    .ok_or("Review expired.")?;
                if op == "reject" {
                    self.set_receipt_state(ticket, session::ReceiptState::Denied);
                    self.window.discard()?;
                    return Ok(json!({"phase":"rejected"}));
                }
                let current = match fs::read_to_string(self.root.join(FILE)) {
                    Ok(source) => source,
                    Err(_) => {
                        self.set_receipt_state(ticket, session::ReceiptState::Conflict);
                        return Err("Cannot read the module.".into());
                    },
                };
                let (patch, pick) = match self.window.approve(ticket, current) {
                    Ok(pair) => pair,
                    Err(err) => {
                        self.set_receipt_state(ticket, session::ReceiptState::Conflict);
                        return Err(err);
                    },
                };
                let write = match commit_reviewed(self.root.clone(), "explorer", patch, || {}) {
                    Ok(rx) => rx,
                    Err(_) => {
                        self.set_receipt_state(ticket, session::ReceiptState::Conflict);
                        return Err("Cannot start the save.".into());
                    },
                };
                match write.recv() {
                    Ok(Ok(())) => {
                        self.set_receipt_state(ticket, session::ReceiptState::Written);
                        self.applied = pick;
                        Ok(json!({"phase":if self.applied.is_some() {"applied"} else {"undone"}}))
                    },
                    Ok(Err(e)) => {
                        self.set_receipt_state(ticket, session::ReceiptState::Conflict);
                        Err(format!("Save failed ({e})."))
                    },
                    Err(_) => {
                        self.set_receipt_state(ticket, session::ReceiptState::Conflict);
                        Err("Save interrupted.".into())
                    },
                }
            },
            _ => Err("Unknown operation.".into()),
        }
    }

    fn preview(&mut self, msg: &Value) -> Reply {
        if msg["request"] != self.seq {
            return Err("Inspect the current file again.".into());
        }
        let pick = self.offer.take().ok_or("No current offer.")?;
        let next = OPTIONS
            .iter()
            .copied()
            .find(|&m| msg["minimum"] == m && m <= pick.width)
            .ok_or("Choose an offered width.")?;
        self.prepare(pick, Some(next))
    }

    fn prepare(&mut self, pick: Pick, next: Option<u32>) -> Reply {
        self.seq += 1;
        let inverse = self.applied.as_ref().map(|a| a.inverse.clone());
        let sample = self.window.preview(self.seq, pick.clone(), next, inverse)?;
        self.pending = Some(self.seq);
        Ok(
            json!({"phase":"preview","ticket":self.seq,"name":pick.label,"width":pick.width,
            "minimum":pick.minimum,"next":next.unwrap_or(MINIMUM),"reverse":next.is_none(),"sample":sample}),
        )
    }
}
