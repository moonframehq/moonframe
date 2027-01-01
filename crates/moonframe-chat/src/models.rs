//! Private provider setup. Only Simple's guarded Models page can
//! send `{ models = { ticket, op, ... } }`. Replies go back to the same
//! window and component, never through app.chat or the chat transcript.
//! The public pickers are refreshed through the ordinary agents inventory.

// keep-sorted start
pub(super) mod availability;
pub(super) mod pin;
mod pipe;
pub(super) mod refresh;
mod remote;
// keep-sorted end

use {
    crate::{Chats, lock, send_to},
    moonframe_providers::{Handle, Origin},
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
    },
};

const PAGE: &str = "settings-models/simple-models#page";
const UPDATE: &str = "Update sheprd-acp to a build with Lumen and provider settings.";

struct Job {
    ticket: String,
    control: Arc<pipe::Control>,
    callback: mpsc::Sender<String>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.control.cancelled.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub(super) struct Management {
    jobs: BTreeMap<Origin, Job>,
    sessions: BTreeMap<Origin, Arc<remote::Session>>,
    changed: Arc<AtomicBool>,
    waiting: Vec<String>,
}

impl Management {
    pub(super) fn suspend(&mut self) {
        if !self.jobs.is_empty() || !self.sessions.is_empty() || !self.waiting.is_empty() {
            // Drop revokes approvals and cancels callbacks in flight.
            *self = Self::default();
        }
    }

    pub(super) fn changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }
}

/// Never let another app inherit the desktop's provider profile.
pub(crate) fn profile() -> &'static str {
    if moonframe_providers::profile() == Some("simple") {
        "simple"
    } else {
        "moonframe"
    }
}

impl Chats {
    pub(super) fn manage_models(&mut self, host: &Handle, from: &str, request: &Value) {
        if from != PAGE
            || profile() != "simple"
            || host.settings().get("models").and_then(|v| v.as_str()) != Some("settings-models")
        {
            return;
        }
        let origin = host.origin();
        let Some(ticket) = request["ticket"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 96)
        else {
            return;
        };
        if matches!(
            request["op"].as_str(),
            Some("cancel" | "callback" | "close")
        ) && !self.models.matches(origin, request)
        {
            return;
        }
        if request["op"] == "close" {
            self.models.close(origin);
            return;
        }
        if request["op"] == "cancel" {
            if self
                .models
                .jobs
                .get(&origin)
                .is_some_and(|job| job.ticket == ticket)
            {
                self.models.jobs.remove(&origin);
            }
            return;
        }
        let available = lock(&self.state).moltis_available();
        if !available {
            self.models.suspend();
        }
        if request["op"] == "callback" {
            if let Some(job) = self
                .models
                .jobs
                .get(&origin)
                .filter(|job| job.ticket == ticket)
                && let Some(input) = request["input"].as_str()
                && job.control.callback(input)
            {
                let callback = job.callback.clone();
                let input = input.to_owned();
                if let Some(session) = self.models.sessions.get(&origin).cloned() {
                    // A login can outlive a saved host. Check again off-thread
                    // before writing anything to the original helper.
                    let _ = thread::Builder::new()
                        .name("chat-callback".into())
                        .spawn(move || {
                            if session.verify() {
                                let _ = callback.send(input);
                            }
                        });
                } else {
                    let _ = callback.send(input);
                }
            }
            return;
        }
        let fail = |message: &str| {
            send_to(
                host,
                origin,
                PAGE,
                &json!({"ticket":ticket,"event":"error","message":message}),
            );
        };
        let Some(program) = self.program.clone() else {
            return fail(UPDATE);
        };
        // Do not even hand a key to an older binary that could interpret
        // the subcommand as an agent name.
        if !available {
            return fail(UPDATE);
        }
        let Some(input) = pipe::request(request) else {
            return fail("Check the provider details and try again.");
        };
        let Ok(session) = self
            .models
            .route(origin, request, ticket, &input.op, self.isolated)
        else {
            return fail("Choose and approve the saved computer again.");
        };
        let authorize = request["authorize"] == true;
        let list_hosts = session.is_none() && !self.isolated && request["op"] == "snapshot";
        let change = session.is_none()
            && match request["op"].as_str() {
                Some("test") => false,
                Some("local") => !matches!(
                    request["action"]["kind"].as_str(),
                    Some("status" | "search")
                ),
                _ => true,
            };
        let changed = Arc::clone(&self.models.changed);
        let (callback, callbacks) = mpsc::channel();
        let control = Arc::new(pipe::Control::default());
        let job = Job {
            ticket: ticket.to_owned(),
            control: control.clone(),
            callback,
        };
        // Reclaim completed requests also for windows that have since closed.
        self.models
            .jobs
            .retain(|_, old| Arc::strong_count(&old.control) > 1);
        self.models.jobs.insert(origin, job);
        let target = host.clone();
        let id = ticket.to_owned();
        let started = thread::Builder::new()
            .name("chat-models".into())
            .spawn(move || {
                pipe::run(
                    match &session {
                        Some(remote) => pipe::Destination::Remote(remote, authorize),
                        None => pipe::Destination::Local(&program),
                    },
                    &input,
                    &control,
                    &callbacks,
                    |mut event: Value| {
                        if list_hosts && event["event"] == "result" {
                            event["hosts"] = remote::choices();
                        }
                        event["ticket"] = json!(id);
                        if let Ok(message) = moonframe_providers::from_json(&event) {
                            target.send_to_origin(origin, PAGE, message);
                            return;
                        }
                        let problem = json!({
                            "ticket":id, "event":"error",
                            "message":"The provider catalog exceeds Simple’s display limit."
                        });
                        send_to(&target, origin, PAGE, &problem);
                    },
                );
                if change {
                    // Even cancellation can race a committed change.
                    changed.store(true, Ordering::Release);
                    target.wake();
                }
            });
        if started.is_err() {
            self.models.jobs.remove(&origin);
            fail("Could not start provider setup.");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
