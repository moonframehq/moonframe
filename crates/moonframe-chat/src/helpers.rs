//! One proposal per local Simple chat. Only a starter can redeem it, once.
//! Workers hold a weak link back to their chat and a revocable action ticket.
use {
    crate::{Chats, Handle, Shared, State, lock},
    moonframe_providers::{Natives, to_json},
    serde_json::{Value, json},
    std::{
        path::Path,
        sync::{
            Arc, Mutex, PoisonError, Weak,
            atomic::{AtomicBool, AtomicU64, Ordering},
        },
        thread,
    },
};

const LIMIT: usize = 5;
const STOP: u64 = u64::MAX;

#[derive(Clone, Default)]
pub struct Bridge(Arc<Mutex<Option<Link>>>);

#[derive(Clone)]
struct Link {
    state: Weak<Mutex<State>>,
    host: Handle,
}

type Run = Box<dyn FnOnce(&Worker) -> Result<String, String> + Send>;

pub struct Task {
    pub name: String,
    pub task: String,
    pub controls: Vec<String>,
    pub actions: Vec<moonframe_core::Acting>,
    pub run: Run,
}

#[derive(Default)]
pub(crate) struct Teams {
    serial: u64,
    batches: Vec<Batch>,
}

struct Batch {
    id: String,
    chat: String,
    target: String,
    pending: bool,
    remember: bool,
    grants: Vec<(String, moonframe_core::Acting)>,
    rows: Vec<Row>,
}

struct Row {
    info: Value,
    task: Option<Task>,
    ticket: Ticket,
}

#[derive(Clone, Default)]
pub struct Ticket(Arc<TicketState>);

#[derive(Default)]
struct TicketState {
    version: AtomicU64,
    cancelled: AtomicBool,
}

impl Ticket {
    pub fn valid(&self, version: u64) -> bool {
        version != STOP && self.0.version.load(Ordering::Acquire) == version && !self.cancelled()
    }

    fn stop(&self) {
        self.0.version.store(STOP, Ordering::Release);
    }

    fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Release);
    }

    fn cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    fn active(&self) -> bool {
        self.0.version.load(Ordering::Acquire) != STOP && !self.cancelled()
    }
}

pub struct Worker {
    link: Link,
    pub id: String,
    pub ticket: Ticket,
}

impl Worker {
    /// A native pointer can outlive the final action. Revoke its exact ticket
    /// immediately, without waiting on the chat lock on the window thread.
    pub fn pointer_stop(&self) -> impl FnOnce() + Send + 'static {
        let ticket = self.ticket.clone();
        let host = self.link.host.clone();
        move || {
            ticket.cancel();
            host.wake();
        }
    }

    pub fn instructions(&self) -> Result<(u64, String), String> {
        let shared = self.link.state.upgrade().ok_or("Chat closed")?;
        let state = lock(&shared);
        let row = state
            .teams
            .rows()
            .find(|r| r.info["id"] == self.id && r.ticket.active())
            .ok_or("Stopped")?;
        Ok((
            row.ticket.0.version.load(Ordering::Acquire),
            row.info["guidance"].as_str().unwrap_or_default().to_owned(),
        ))
    }

    pub fn acted(&self, label: &str) {
        self.update("Acted", label, false);
    }

    pub fn progress(&self, line: &str) {
        self.update("Working", line, false);
    }

    fn update(&self, status: &str, line: &str, end: bool) {
        let Some(shared) = self.link.state.upgrade() else {
            return;
        };
        let mut state = lock(&shared);
        let Some(row) = state
            .teams
            .batches
            .iter_mut()
            .flat_map(|b| &mut b.rows)
            .find(|r| r.info["id"] == self.id && r.ticket.active())
        else {
            return;
        };
        if end {
            row.ticket.stop();
        }
        let status = if status == "Acted" {
            if let Some(remaining) = row.info["remaining"].as_array_mut() {
                remaining.retain(|control| control != line);
            }
            "Working"
        } else if status == "Done"
            && row.info["remaining"]
                .as_array()
                .is_some_and(|r| !r.is_empty())
        {
            "Review"
        } else {
            status
        };
        row.info["status"] = json!(status);
        row.info["detail"] = json!(line.chars().take(800).collect::<String>());
        if let Some(log) = row.info["log"].as_array_mut() {
            if log.len() >= 16 {
                log.remove(0);
            }
            log.push(json!(line.chars().take(180).collect::<String>()));
        }
        state.dirty = true;
        drop(state);
        self.link.host.wake();
    }

    fn start(self, task: Task) {
        let worker = Self {
            link: self.link.clone(),
            id: self.id.clone(),
            ticket: self.ticket.clone(),
        };
        let started =
            thread::Builder::new()
                .name("simple-helper".into())
                .spawn(move || match (task.run)(&worker) {
                    Ok(result) => worker.update("Done", &result, true),
                    Err(why) => worker.update("Failed", &why, true),
                });
        if let Err(error) = started {
            self.update("Failed", &error.to_string(), true);
        }
    }
}

impl Bridge {
    pub fn register(&self, mut natives: Natives) -> Natives {
        let bridge = self.clone();
        natives.insert(
            "chat".into(),
            Arc::new(move || {
                let mut chats = Chats::default();
                chats.bridge = bridge.clone();
                Box::new(chats)
            }),
        );
        natives
    }

    pub(crate) fn bind(&self, host: &Handle, shared: &Shared) {
        if to_json(host.settings())["helpers"] == true {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Link {
                state: Arc::downgrade(shared),
                host: host.clone(),
            });
        }
    }

    pub fn propose(
        &self,
        window: &str,
        target: String,
        tasks: Vec<Task>,
    ) -> Result<String, String> {
        let link = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or("Helpers are disabled")?;
        let shared = link.state.upgrade().ok_or("Chat closed")?;
        let mut state = lock(&shared);
        let chat = state.parent(window)?;
        state.dirty |= state.teams.apply_stops();
        let proposing = !tasks.is_empty();
        let mut result = state.teams.offer(&chat, target, tasks)?;
        if !proposing {
            return Ok(result);
        }
        let mut jobs = Vec::new();
        if let Some(batch) = state.teams.batches.last_mut()
            && batch.remember
        {
            jobs = batch.start();
            result = "Started under the permission remembered for this chat. Call helpers without tasks for their reports.".into();
        }
        state.dirty = true;
        drop(state);
        link.start(jobs);
        link.host.wake();
        Ok(result)
    }
}

impl State {
    fn parent(&self, window: &str) -> Result<String, String> {
        let mut matching = self.chats.iter().filter(|c| {
            c.owner == "shell"
                && c.host.is_none()
                && !c.closing
                && Path::new(&c.cwd).file_name().is_some_and(|n| n == window)
        });
        let chat = matching
            .next()
            .ok_or("Only a local Simple chat can ask for helpers")?;
        if self.detached || matching.next().is_some() {
            return Err("Ambiguous or closed chat".into());
        }
        Ok(chat.id.clone())
    }

    pub(crate) fn share_helpers(&mut self) -> Vec<Value> {
        self.teams.batches.retain(|b| {
            if self.chats.iter().any(|c| c.id == b.chat && !c.closing) {
                return true;
            }
            b.stop();
            false
        });
        self.teams.batches.iter().map(Batch::snapshot).collect()
    }
}

type Start = (String, Ticket, Task);

impl Link {
    fn start(&self, jobs: Vec<Start>) {
        for (id, ticket, task) in jobs {
            Worker {
                link: self.clone(),
                id,
                ticket,
            }
            .start(task);
        }
    }
}

impl Batch {
    fn start(&mut self) -> Vec<Start> {
        self.pending = false;
        self.rows
            .iter_mut()
            .filter_map(|r| {
                r.info["status"] = json!("Working");
                Some((
                    r.info["id"].as_str()?.to_owned(),
                    r.ticket.clone(),
                    r.task.take()?,
                ))
            })
            .collect()
    }

    fn stop(&self) {
        for row in &self.rows {
            row.ticket.stop();
        }
    }

    fn snapshot(&self) -> Value {
        json!({"id":self.id,"chat":self.chat,"target":self.target,"pending":self.pending,"remember":self.remember,
            "rows":self.rows.iter().map(|r| &r.info).collect::<Vec<_>>()})
    }
}

impl Teams {
    fn rows(&self) -> impl Iterator<Item = &Row> {
        self.batches.iter().flat_map(|b| &b.rows)
    }

    pub(crate) fn stop(&self) {
        for b in &self.batches {
            b.stop();
        }
    }

    /// Called on the provider thread after a pointer wakes it, or before a
    /// proposal reads the reports. Preserve reports that already finished.
    pub(crate) fn apply_stops(&mut self) -> bool {
        let mut changed = false;
        for batch in &mut self.batches {
            for row in &mut batch.rows {
                if !row.ticket.cancelled() {
                    continue;
                }
                changed |= std::mem::take(&mut batch.remember);
                if row.info["status"] == "Working" {
                    row.info["status"] = json!("Stopped");
                    changed = true;
                }
            }
        }
        changed
    }

    fn offer(&mut self, chat: &str, target: String, tasks: Vec<Task>) -> Result<String, String> {
        let previous = self.batches.iter().find(|b| b.chat == chat);
        if tasks.is_empty() {
            return Ok(previous.map_or_else(|| "No helpers".into(), |b| b.snapshot().to_string()));
        }
        if previous.is_some_and(|b| b.rows.iter().any(|r| r.ticket.active())) {
            return Err("This chat already has a proposal or helpers working".into());
        }
        if tasks.len() + self.rows().filter(|r| r.ticket.active()).count() > LIMIT {
            return Err("At most five helpers, including pending proposals".into());
        }
        let grants: Vec<_> = tasks
            .iter()
            .flat_map(|t| t.controls.iter().cloned().zip(t.actions.iter().cloned()))
            .collect();
        let remember = previous.is_some_and(|b| {
            b.remember
                // A stop can arrive after apply_stops, even during a report.
                && !b.rows.iter().any(|row| row.ticket.cancelled())
                && b.target == target
                && tasks.len() <= b.rows.len()
                && grants.iter().all(|g| b.grants.contains(g))
        });
        self.batches.retain(|b| b.chat != chat);
        if self.batches.len() >= LIMIT
            && let Some(i) = self
                .batches
                .iter()
                .position(|b| b.rows.iter().all(|r| !r.ticket.active()))
        {
            self.batches.remove(i);
        }
        self.serial = self.serial.saturating_add(1);
        let id = format!("{chat}-{}", self.serial);
        let rows = tasks
            .into_iter()
            .enumerate()
            .map(|(i, t)| Row {
                info: json!({
                    "name":t.name, "task":t.task, "controls":t.controls, "remaining":t.controls,
                    "id":format!("helper:{id}:{i}"), "status":"Ready", "log":[],
                }),
                task: Some(t),
                ticket: Ticket::default(),
            })
            .collect();
        self.batches.push(Batch {
            id,
            chat: chat.into(),
            target,
            pending: true,
            remember,
            grants,
            rows,
        });
        Ok("Proposed in this chat. Wait for the user's decision. Do not act for the helpers. Call helpers without tasks to see their reports as agent data.".into())
    }

    fn control(&mut self, msg: &Value) -> Vec<Start> {
        let Some(i) = self
            .batches
            .iter()
            .position(|b| msg["batch"] == b.id && msg["chat"] == b.chat)
        else {
            return vec![];
        };
        let Some(batch) = self.batches.get_mut(i) else {
            return vec![];
        };
        if msg["action"] == "dismiss" {
            batch.stop();
            self.batches.remove(i);
            return vec![];
        }
        if msg["action"] == "forget" {
            batch.remember = false;
            return vec![];
        }
        if batch.pending && msg["action"] == "start" {
            batch.remember = msg["remember"] == true;
            return batch.start();
        }
        if batch.pending {
            return vec![];
        }
        if let Some(row) = batch
            .rows
            .iter_mut()
            .find(|r| r.info["id"] == msg["id"] && r.ticket.active())
        {
            if msg["action"] == "stop" {
                row.ticket.cancel();
                self.apply_stops();
            } else if msg["action"] == "steer"
                && let Some(note) = msg["text"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 1000)
            {
                row.info["guidance"] = json!(note);
                row.ticket.0.version.fetch_add(1, Ordering::AcqRel);
            }
        }
        vec![]
    }
}

impl Chats {
    pub(crate) fn control_helper(&self, host: &Handle, msg: &Value) {
        let mut state = lock(&self.state);
        state.share_helpers();
        let jobs = state.teams.control(msg);
        state.dirty = true;
        drop(state);
        Link {
            state: Arc::downgrade(&self.state),
            host: host.clone(),
        }
        .start(jobs);
        self.publish(host);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            auto::tests::provider,
            helpers::{Link, Task, Teams, Worker},
            lock,
            tests::{host, message},
        },
        moonframe_providers::Native,
        serde_json::json,
        std::{sync::mpsc, time::Duration},
    };

    fn task(name: &str) -> Task {
        Task {
            name: name.into(),
            task: "Read".into(),
            controls: vec![],
            actions: vec![],
            run: Box::new(|_| Ok("Read".into())),
        }
    }

    #[test]
    #[ignore = "timing"]
    fn publish_with_three_helpers() {
        let chats = provider();
        let dir = tempfile::tempdir().unwrap();
        let (host, seen) = host("{}", dir.path());
        let mut state = lock(&chats.state);
        let tasks = ["A", "B", "C"].map(task);
        state
            .teams
            .offer("c1", "window-1".into(), tasks.into())
            .unwrap();
        let _jobs = state
            .teams
            .control(&json!({"chat":"c1","batch":"c1-1","action":"start"}));
        drop(state);
        let mut samples = Vec::new();
        for _ in 0..1000 {
            lock(&chats.state).dirty = true;
            let start = std::time::Instant::now();
            chats.publish(&host);
            samples.push(start.elapsed().as_nanos());
            seen.lock().unwrap().clear();
        }
        samples.sort_unstable();
        eprintln!(
            "Chat publish, three helpers: median {} ns, p95 {} ns",
            samples[500], samples[949]
        );
    }

    #[test]
    fn unused_controls_and_failures_are_visible_and_terminal() {
        let chats = provider();
        let dir = tempfile::tempdir().unwrap();
        let (host, _) = host("{}", dir.path());
        let mut state = lock(&chats.state);
        let mut check = task("Check");
        check.controls = vec!["first".into(), "last".into()];
        state
            .teams
            .offer("c1", "window-1".into(), vec![check, task("Other")])
            .unwrap();
        let jobs = state
            .teams
            .control(&json!({"chat":"c1","batch":"c1-1","action":"start"}));
        drop(state);
        for (id, ticket, job) in jobs {
            let worker = Worker {
                id,
                ticket,
                link: Link {
                    state: std::sync::Arc::downgrade(&chats.state),
                    host: host.clone(),
                },
            };
            if job.name == "Check" {
                worker.acted("first");
                worker.update("Done", "Skipped last", true);
            } else {
                worker.update("Failed", "Offline", true);
            }
            worker.progress("Late");
            assert!(worker.instructions().is_err());
        }
        let rows = lock(&chats.state).share_helpers()[0]["rows"].clone();
        assert_eq!(rows[0]["status"], "Review");
        assert_eq!(rows[0]["remaining"], json!(["last"]));
        assert_eq!(rows[1]["status"], "Failed");
        assert_eq!(rows[1]["detail"], "Offline");
    }

    #[test]
    fn only_shell_starts_once_and_workers_overlap() {
        let mut chats = provider();
        let dir = tempfile::tempdir().unwrap();
        let (host, _) = host(r#"{"helpers":true}"#, dir.path());
        chats.bridge.bind(&host, &chats.state);
        lock(&chats.state).chats[0].cwd = "/mods/window-1".into();
        let (tx, rx) = mpsc::channel();
        let mut release = Vec::new();
        let tasks = ["A", "B", "C"]
            .into_iter()
            .map(|name| {
                let tx = tx.clone();
                let (go, wait) = mpsc::channel();
                release.push(go);
                Task {
                    run: Box::new(move |worker| {
                        tx.send((worker.id.clone(), worker.ticket.clone())).unwrap();
                        wait.recv_timeout(Duration::from_secs(5)).unwrap();
                        Ok(name.into())
                    }),
                    ..task(name)
                }
            })
            .collect();
        assert!(
            chats
                .bridge
                .propose("window-2", "window-2".into(), vec![task("bad")])
                .is_err()
        );
        chats
            .bridge
            .propose("window-1", "window-1".into(), tasks)
            .unwrap();
        let start = message(r#"{"helper":{"action":"start","chat":"c1","batch":"c1-1"}}"#);
        for from in ["window-1", "shell#copy", "window-1/helper-team#test"] {
            chats.receive(&host, from, start.clone());
        }
        assert!(lock(&chats.state).teams.batches[0].pending);
        chats.receive(&host, "shell/helper-team#one", start.clone());
        chats.receive(&host, "shell", start);
        let running: Vec<_> = (0..3)
            .map(|_| rx.recv_timeout(Duration::from_secs(3)).unwrap())
            .collect();
        assert_ne!(running[0].0, running[1].0);
        assert!(rx.try_recv().is_err());
        let control = |action: &str| {
            message(&json!({"helper":{"action":action,"chat":"c1","batch":"c1-1","id":running[0].0,"text":"Hold off"}}).to_string())
        };
        chats.receive(&host, "shell", control("steer"));
        assert!(!running[0].1.valid(0));
        assert!(running[0].1.valid(1));
        chats.receive(&host, "shell", control("stop"));
        assert!(!running[0].1.valid(1));
        assert!(running[1].1.valid(0));
        lock(&chats.state).chats.clear();
        lock(&chats.state).share_helpers();
        assert!(running.iter().all(|(_, t)| !t.active()));
        for send in release {
            send.send(()).unwrap();
        }
    }

    #[test]
    fn pointer_stop_cancels_the_ticket_and_revokes_reuse_even_after_the_report() {
        for finished in [false, true] {
            let chats = provider();
            let dir = tempfile::tempdir().unwrap();
            let (host, _) = host(r#"{"helpers":true}"#, dir.path());
            chats.bridge.bind(&host, &chats.state);
            let mut state = lock(&chats.state);
            state.chats[0].cwd = "/mods/window-1".into();
            let tasks = || vec![task("Review"), task("Tests")];
            state.teams.offer("c1", "window-1".into(), tasks()).unwrap();
            let jobs = state.teams.control(&json!({
                "chat":"c1","batch":"c1-1","action":"start","remember":true
            }));
            assert!(state.teams.batches[0].remember);
            let worker = Worker {
                id: jobs[0].0.clone(),
                ticket: jobs[0].1.clone(),
                link: Link {
                    state: std::sync::Arc::downgrade(&chats.state),
                    host: host.clone(),
                },
            };
            drop(state);
            let stop = worker.pointer_stop();
            if finished {
                worker.update("Done", "Reviewed", true);
            }
            // Native Stop must work while another thread holds the chat lock.
            let state = lock(&chats.state);
            stop();
            assert!(!worker.ticket.valid(0));
            assert!(jobs[1].1.valid(0));
            drop(state);
            worker.update("Failed", "Late error", true);
            let snapshot = chats
                .bridge
                .propose("window-1", "window-1".into(), vec![])
                .unwrap();
            let snapshot: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
            assert_eq!(snapshot["remember"], false);
            assert_eq!(
                snapshot["rows"][0]["status"],
                if finished {
                    "Done"
                } else {
                    "Stopped"
                }
            );
            assert_eq!(snapshot["rows"][1]["status"], "Working");
            jobs[1].1.stop();
            chats
                .bridge
                .propose("window-1", "window-1".into(), tasks())
                .unwrap();
            assert!(lock(&chats.state).teams.batches[0].pending);
        }
    }

    #[test]
    fn remembered_permission_is_bound_to_the_chat_target_count_and_action() {
        use moonframe_core::{Acting, Action, Data};
        let control = |value: &str| Task {
            actions: vec![Acting::Send {
                owner: "window-1".into(),
                action: Action::Send {
                    to: None,
                    msg: Data::String(value.into()),
                },
            }],
            controls: vec!["Check".into()],
            ..task("test")
        };
        for (target, tasks, permitted) in [
            ("window-1", vec![control("a")], true),
            ("window-2", vec![control("a")], false),
            ("window-1", vec![control("b")], false),
            ("window-1", vec![control("a"), task("other")], false),
        ] {
            let mut teams = Teams::default();
            teams
                .offer("a", "window-1".into(), vec![control("a")])
                .unwrap();
            let jobs =
                teams.control(&json!({"chat":"a","batch":"a-1","action":"start","remember":true}));
            jobs[0].1.stop();
            teams.offer("a", target.into(), tasks).unwrap();
            assert_eq!(teams.batches[0].remember, permitted);
        }
    }

    #[test]
    fn quota_and_stale_approval() {
        let mut teams = Teams::default();
        teams
            .offer("a", "window-1".into(), (0..5).map(|_| task("a")).collect())
            .unwrap();
        assert!(
            teams
                .offer("b", "window-2".into(), vec![task("six")])
                .is_err()
        );
        teams.control(&json!({"chat":"a","batch":"a-1","action":"dismiss"}));
        teams
            .offer("a", "window-1".into(), vec![task("new")])
            .unwrap();
        assert!(
            teams
                .control(&json!({"chat":"a","batch":"a-1","action":"start"}))
                .is_empty()
        );
        assert!(teams.batches[0].pending);
    }
}
