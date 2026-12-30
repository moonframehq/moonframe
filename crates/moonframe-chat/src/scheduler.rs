//! Simple is one receiver of the shared protocol. All socket and disk work,
//! including callbacks while the activity is hidden, belongs to this worker.
//! Only a small badge goes to app.chat. Plans and results go to the guarded mod.
// keep-sorted start
mod agenda;
mod clicks;
mod client;
mod delivery;
mod elsewhere;
mod events;
mod form;
mod plugins;
#[cfg(test)]
mod tests;
mod turn;
// keep-sorted end

use {
    crate::{Chats, Shared, lock, send, warm::Warm},
    anyhow::{Context, Result, bail, ensure},
    client::{McpRole, Rpc, read, save},
    moonframe_providers::Handle,
    moonframe_reach::Computers,
    serde_json::{Value as V, json},
    std::{
        collections::{HashMap, HashSet},
        fs,
        path::Path,
        sync::mpsc::{self, Sender},
        thread,
        time::Duration,
    },
};

pub(crate) use client::Home;

/// The guarded mod, and where the shell shows it: the same code as an
/// instance of its own, with a state of its own. Nothing within it counts.
const PAGES: &[&str] = &[
    // keep-sorted start
    "schedules",
    "schedules#shown",
    // keep-sorted end
];

pub(super) fn is_page(from: &str) -> bool {
    PAGES.contains(&from)
}

fn request() -> String {
    herdr_chat_protocol::CommandId::random().0.to_string()
}
fn string<'a>(v: &'a V, k: &str) -> Result<&'a str> {
    v[k].as_str().context("Missing scheduler field")
}

enum Event {
    // keep-sorted start
    Changed,
    Disconnected,
    Forget(String),
    Stop,
    Ui(V),
    // keep-sorted end
}

#[derive(Default)]
pub(super) struct Runtime {
    pub(super) badge: V,
    turns: HashMap<String, turn::Guard>,
    recovering: bool,
    recovered: HashSet<String>,
    waiting: HashSet<String>,
    resume: HashSet<String>,
}

pub(super) struct Bridge {
    pub(super) home: Home,
    tx: Sender<Event>,
    elsewhere: Option<elsewhere::Elsewhere>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.tx.send(Event::Stop);
    }
}
impl Bridge {
    pub(super) fn start(
        host: &Handle,
        shared: Shared,
        store: &Path,
        computers: Option<Computers>,
    ) -> Option<Self> {
        let home = Home::new(store)?;
        let (tx, rx) = mpsc::channel();
        let mut worker = Worker {
            home: home.clone(),
            streams: events::Streams::start(&home),
            shared,
            host: host.clone(),
            tx: tx.clone(),
            selected: None,
            listener: None,
            plans: HashMap::new(),
            refused: None,
        };
        thread::Builder::new()
            .name("simple-schedules".into())
            .spawn(move || worker.listen(rx))
            .ok()?;
        let _ = tx.send(Event::Changed);
        let elsewhere =
            computers.map(|computers| elsewhere::Elsewhere::new(host, computers, store));
        Some(Self {
            home,
            tx,
            elsewhere,
        })
    }

    pub(super) fn forget(&self, chat: &str) {
        let _ = self.tx.send(Event::Forget(chat.to_owned()));
    }

    pub(super) fn ui(&self, message: V) {
        if message["scheduler"] == "elsewhere" {
            if let Some(elsewhere) = &self.elsewhere {
                elsewhere.receive(&message);
            }
            return;
        }
        let _ = self.tx.send(Event::Ui(message));
    }
}

struct Worker {
    home: Home,
    streams: events::Streams,
    shared: Shared,
    host: Handle,
    tx: Sender<Event>,
    selected: Option<String>,
    listener: Option<client::Listener>,
    /// Each job's plan and the revision it is of: a plan never changes within one.
    plans: HashMap<String, (V, V)>,
    /// Why the person's last click changed nothing, until their next one.
    refused: Option<String>,
}

// Only an enabled service without a listener needs a timer. UI commands
// and shutdown can interrupt even the longest backoff.
fn next_event(rx: &mpsc::Receiver<Event>, retry: Option<Duration>) -> Option<Event> {
    let Some(delay) = retry else {
        return rx.recv().ok();
    };
    match rx.recv_timeout(delay) {
        Ok(event) => Some(event),
        Err(mpsc::RecvTimeoutError::Timeout) => Some(Event::Changed),
        Err(mpsc::RecvTimeoutError::Disconnected) => None,
    }
}

impl Worker {
    fn listen(&mut self, rx: mpsc::Receiver<Event>) {
        let mut previous = V::Null;
        let mut queued = None;
        let mut retry = None;
        while let Some(event) = queued.take().or_else(|| next_event(&rx, retry)) {
            let message = match event {
                Event::Stop => break,
                Event::Forget(id) => {
                    if let Err(e) = self.home.forget(&id) {
                        tracing::warn!("scheduler: cannot revoke chat: {e}")
                    }
                    continue;
                },
                Event::Disconnected => {
                    self.listener = None;
                    V::Null
                },
                Event::Changed => {
                    // One resource change per receipt can arrive in a burst.
                    // Each refresh fetches the entire outstanding queue.
                    while let Ok(next) = rx.try_recv() {
                        if !matches!(next, Event::Changed) {
                            queued = Some(next);
                            break;
                        }
                    }
                    V::Null
                },
                Event::Ui(m) => m,
            };
            let data = self.run_message(&message, &previous);
            retry = if self.listener.is_none() && self.home.dir.join("enabled").is_file() {
                Some(retry.map_or(Duration::from_secs(1), |delay| {
                    (delay * 2).min(Duration::from_secs(30))
                }))
            } else {
                None
            };
            // The page shows that a click waits until an answer comes.
            let awaited = message["scheduler"]
                .as_str()
                .is_some_and(|op| op != "feeds");
            if data == previous && !awaited {
                continue;
            }
            let badge = json!({
                "enabled":data["enabled"]==true,
                "count":data["jobs"].as_array().map_or(0,Vec::len),
                "pending":data["reviews"].as_array().map_or(0,Vec::len),
                "attention":data["error"].is_string()||data["holds"].as_array().is_some_and(|h|!h.is_empty()),
                "unread":data["unread"]==true,
            });
            let mut state = lock(&self.shared);
            if badge != state.scheduler.badge {
                state.scheduler.badge = badge;
                state.dirty = true;
                self.host.wake();
            }
            drop(state);
            for page in PAGES {
                send(&self.host, page, &json!({"schedules":data}));
            }
            previous = data;
        }
    }

    // It was started without the scheduler, so no chat may take it. Ending it
    // waits for an agent still on its way, seconds at times: not here, where
    // the page waits for its answer.
    fn forget_warm(&self) {
        let warm = lock(&self.shared).warm.take();
        let Some(warm) = warm else {
            return;
        };
        let tx = self.tx.clone();
        let end = move |warm: Warm| {
            let id = warm.chat.id.clone();
            warm.end();
            let _ = tx.send(Event::Forget(id));
        };
        // Handed over only once the thread runs: one that cannot start leaves
        // it here to end.
        let (hand, given) = mpsc::channel::<Warm>();
        let ending = thread::Builder::new()
            .name("schedule-warm-end".into())
            .spawn({
                let end = end.clone();
                move || {
                    if let Ok(warm) = given.recv() {
                        end(warm);
                    }
                }
            });
        if let Err(e) = ending {
            tracing::warn!("scheduler: no thread to end the chat started ahead: {e}");
        }
        if let Err(mpsc::SendError(warm)) = hand.send(warm) {
            end(warm);
        }
    }

    fn connect(&mut self, enable: bool) -> Result<bool> {
        if self.listener.is_some() {
            return Ok(true);
        }
        if !self.home.start(enable)? {
            ensure!(
                !self.home.dir.join("enabled").try_exists()?,
                "Missing scheduler credential"
            );
            crate::link::recover_permissions(&mut lock(&self.shared), HashSet::new());
            return Ok(false);
        }
        if enable {
            self.forget_warm();
        }
        let listener = self.home.subscribe(self.tx.clone())?;
        self.recover_guards()?;
        self.listener = Some(listener);
        Ok(true)
    }

    // The daemon commits authorization before we send a prompt. A single
    // snapshot covers both that in-flight window and subsequent holds.
    fn recover_guards(&self) -> Result<()> {
        let guards = serde_json::from_value(self.home.admin("guards", json!({}))?)?;
        crate::link::recover_permissions(&mut lock(&self.shared), guards);
        Ok(())
    }

    /// Runs one UI or refresh message, falling back to `previous` on error.
    /// Keeps the outcome of `"save"` even if reading the updated page fails
    /// afterwards, so a completed save closes the form instead of inviting a
    /// duplicate.
    fn run_message(&mut self, m: &V, previous: &V) -> V {
        let op = m["scheduler"].as_str().unwrap_or("refresh");
        let mut saved = if op == "save" {
            json!({"token":m["token"],"ok":false})
        } else {
            V::Null
        };
        let done = self.perform(m, op, &mut saved).and_then(|rpc| match rpc {
            Some((mut rpc, events)) => self.snapshot(&mut rpc, op, saved.clone(), events),
            None => Ok(json!({"enabled":false})),
        });
        done.unwrap_or_else(|error| self.fallback(previous, op, saved, &error))
    }

    fn fallback(&self, previous: &V, op: &str, saved: V, error: &anyhow::Error) -> V {
        let mut data = previous.clone();
        let fresh_refused = self
            .refused
            .as_deref()
            .filter(|_| !matches!(op, "refresh" | "feeds"));
        let phase = if saved["ok"] == true {
            "refresh"
        } else {
            op
        };
        data["error"] = json!(
            fresh_refused
                .map(str::to_owned)
                .unwrap_or_else(|| clicks::plainly(phase, error))
        );
        data["refused"] = json!(fresh_refused.is_some());
        data["saved"] = saved;
        data["connected"] = json!(self.listener.is_some());
        data
    }

    #[cfg(test)]
    fn update(&mut self, m: &V) -> Result<V> {
        let op = m["scheduler"].as_str().unwrap_or("refresh");
        let mut saved = V::Null;
        match self.perform(m, op, &mut saved)? {
            Some((mut rpc, events)) => self.snapshot(&mut rpc, op, saved, events),
            None => Ok(json!({"enabled":false})),
        }
    }

    /// Does `op`. Gives what to read the page with, and why the events of
    /// plugins were not handed over, if they were not.
    fn perform(
        &mut self,
        m: &V,
        op: &str,
        saved: &mut V,
    ) -> Result<Option<(Rpc, Option<anyhow::Error>)>> {
        if !matches!(op, "refresh" | "feeds") {
            self.refused = None;
        }
        if !self.connect(op == "enable")? {
            return Ok(None);
        }
        // Before the rest: an approval counts from the newest event there is.
        let events = self.streams.sync().err();
        if let Some(e) = &events {
            tracing::warn!("scheduler: events not handed over: {e:#}")
        }
        let mut rpc = self.home.rpc(McpRole::Agent)?;
        match op {
            // `dismiss` is a refresh that also forgets why a click was refused.
            "refresh" | "enable" | "read" | "dismiss" => {},
            "feeds" => {
                let mut items = Vec::new();
                for item in m["items"].as_array().into_iter().flatten().take(10) {
                    let title = string(item, "title")?.chars().take(256).collect::<String>();
                    let id = string(item, "id")?.chars().take(128).collect::<String>();
                    items.push(json!({"id":id,"title":title}));
                }
                self.home.admin(
                    "snapshot",
                    json!({"id":"simple-feeds","result":{"items":items}}),
                )?;
            },
            "release" => {
                let chat = self.target(string(m, "binding_id")?)?;
                let s = lock(&self.shared);
                ensure!(
                    !turn::busy(&s, &chat),
                    "Wait for the current turn to finish."
                );
                drop(s);
                self.home.admin(
                    "release_hold",
                    json!({"id":m["delivery_id"],"binding_id":m["binding_id"]}),
                )?;
                lock(&self.shared).scheduler.reconciled(&chat);
            },
            "select" => self.selected = m["job_id"].as_str().map(str::to_owned),
            "approve" | "decline" => self.decide(m, op)?,
            "save" => {
                let done = self.save_form(&mut rpc, m);
                *saved = json!({"token":m["token"],"ok":done.is_ok()});
                self.refused = match done {
                    Ok(notice) => notice.map(str::to_owned),
                    Err(e) => Some(clicks::plainly(op, &e)),
                };
            },
            "pause" | "resume" | "run_now" | "delete" => {
                self.refused = match self.act(&mut rpc, op, m) {
                    Ok(notice) => notice.map(str::to_owned),
                    Err(e) => Some(clicks::plainly(op, &e)),
                };
            },
            _ => bail!("Unknown scheduler operation"),
        }
        Ok(Some((rpc, events)))
    }

    fn snapshot(
        &mut self,
        rpc: &mut Rpc,
        op: &str,
        saved: V,
        events: Option<anyhow::Error>,
    ) -> Result<V> {
        let problem = self.pump().err().or(events);
        // Replayed completion receipts can retire a recovered guard.
        if !lock(&self.shared).scheduler.recovered.is_empty() {
            self.recover_guards()?;
        }
        let mut reviews = self.home.admin("reviews", json!({}))?;
        for r in reviews.as_array_mut().context("Missing reviews")? {
            match self.pin(r) {
                Ok(Some(pin)) => {
                    r["identity"] = pin;
                },
                Ok(None) => {},
                Err(e) => r["blocked"] = json!(e.to_string()),
            }
        }
        let mut jobs = rpc.items("schedule_list", json!({}))?;
        jobs.retain(|j| j["state"] != "deleted");
        let mut data = json!({"enabled":true,"zone":iana_time_zone::get_timezone().unwrap_or_else(|_|"UTC".into()),"connected":true,"reviews":reviews,"jobs":jobs,
            "holds":self.home.admin("holds",json!({}))?});
        for hold in data["holds"].as_array_mut().context("Missing holds")? {
            hold["chat"] = json!(self.target(string(hold, "binding_id")?).ok());
        }
        if let Some(key) = self
            .selected
            .as_deref()
            .filter(|id| jobs.iter().any(|j| j["job_id"] == **id))
        {
            data["detail"] = rpc.call("schedule_get", json!({"job_id":key}))?;
            data["runs"] =
                rpc.call("schedule_runs", json!({"job_id":key,"limit":20}))?["items"].take();
        }
        let mut inbox = self.home.admin("inbox", json!({}))?;
        if let Ok(mut chat) = read(&self.home.dir.join("messages"))
            && let Some(messages) = chat.as_array_mut()
        {
            let list = inbox.as_array_mut().context("Missing inbox")?;
            list.append(messages);
            list.sort_by(|a, b| b["time"].as_str().cmp(&a["time"].as_str()));
            list.truncate(20);
        }
        if let Some(item) = inbox.get(0) {
            let path = self.home.dir.join("seen");
            let stamp = item["time"].to_string();
            if op == "read" {
                save(&path, &stamp)?;
            }
            data["unread"] = json!(fs::read_to_string(path).ok().as_ref() != Some(&stamp));
        }
        for item in inbox.as_array_mut().context("Missing inbox")? {
            let result = item["result"].take();
            item["text"] = json!(
                events::inbox_text(&result)
                    .chars()
                    .take(4096)
                    .collect::<String>()
            );
        }
        data["inbox"] = inbox;
        self.agenda(rpc, &mut data)?;
        data["saved"] = saved;
        data["refused"] = json!(self.refused.is_some());
        if let Some(problem) = self.refused.clone().or(problem.map(|e| e.to_string())) {
            data["error"] = json!(problem);
        }
        Ok(data)
    }

    fn pin(&self, r: &V) -> Result<Option<V>> {
        let d = &r["plan"]["delivery"];
        if d["kind"] == "notify" || matches!(r["operation"].as_str(), Some("pause" | "delete")) {
            return Ok(None);
        }
        let chat = self.target(string(d, "target")?)?;
        // Run now reuses the job revision. Review and dispatch must both
        // validate the original approval, even after a session reconnect.
        if r["operation"] == "run_now" {
            let pin = read(&self.pin_path(r)?).context("Missing local approval")?;
            ensure!(
                pin["chat"] == chat && pin["kind"] == d["kind"],
                "Conversation changed"
            );
            if d["kind"] == "wake_conversation" {
                turn::identity(&lock(&self.shared), &chat, Some(&pin))?;
            }
            return Ok(Some(pin));
        }
        let mut pin = if d["kind"] == "wake_conversation" {
            turn::identity(&lock(&self.shared), &chat, None)?
        } else {
            json!({"chat":chat})
        };
        pin["kind"] = d["kind"].clone();
        Ok(Some(pin))
    }

    fn decide(&self, m: &V, op: &str) -> Result<()> {
        let key = json!({"id":m["review_id"]});
        let r = self.home.admin("review", key.clone())?;
        ensure!(r["status"] == "pending", "Review already closed");
        if op == "decline" {
            self.home.admin(op, key)?;
            return Ok(());
        }
        let pin = self.pin(&r)?;
        if let Some(pin) = &pin {
            ensure!(
                m["identity"] == *pin,
                "Chat changed. Refresh and review again."
            );
        }
        self.settle(&r, pin)
    }

    fn settle(&self, r: &V, pin: Option<V>) -> Result<()> {
        // It hears what comes from here on: approved without knowing the newest
        // event, one published before would count as new.
        if self.reads_events_anew(r) {
            self.streams.sync().context(
                "The plugin's events could not be read, so nothing was approved. Try again in a moment.",
            )?;
        }
        let decision = self.home.admin("approve", json!({"id":r["review_id"]}))?;
        ensure!(
            decision["status"] == "approved",
            "Schedule changed or review expired"
        );
        if let Some(pin) = pin
            && r["operation"] != "run_now"
        {
            save(&self.pin_path(&decision)?, &pin.to_string())?;
        }
        Ok(())
    }
}

impl Rpc {
    fn items(&mut self, name: &str, mut args: V) -> Result<Vec<V>> {
        args["limit"] = json!(100);
        let mut all = Vec::new();
        loop {
            let mut page = self.call(name, args.clone())?;
            all.append(
                page["items"]
                    .as_array_mut()
                    .context("Missing scheduler items")?,
            );
            if !page["next_cursor"].is_string() {
                return Ok(all);
            }
            args["cursor"] = page["next_cursor"].take();
        }
    }
}

impl Chats {
    pub(super) fn tick_scheduler(&mut self, host: &Handle) {
        if self.scheduler.is_none() {
            return;
        }
        let (resume, retry) = {
            let mut s = lock(&self.state);
            if s.scheduler.waiting.is_empty() && s.scheduler.resume.is_empty() {
                return;
            }
            let ready = s.scheduler.waiting.iter().any(|id| !turn::busy(&s, id));
            if ready {
                s.scheduler.waiting.clear()
            }
            (std::mem::take(&mut s.scheduler.resume), ready)
        };
        for id in resume {
            if let Err(e) = self.resume(host, "shell", &id) {
                tracing::warn!("scheduler: cannot resume chat: {e}")
            }
        }
        if retry && let Some(b) = &self.scheduler {
            let _ = b.tx.send(Event::Changed);
        }
    }
}
