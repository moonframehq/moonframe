//! Trusted local shell only. A planner returns editable properties. It
//! never receives a review ticket or decides which component to write.
//! Target routing is driven by declarative host [TargetGrant]s rather than
//! app-specific Rust switches.
use {
    crate::{
        edit::{self, Spec},
        review::{Pick, Reviewer},
    },
    moonframe_core::{Data, SHELL},
    moonframe_providers::{Handle, Native, to_json, window_agent::review::ReviewCopy},
    serde_json::{Map, Value, json},
    std::{
        collections::BTreeMap,
        path::PathBuf,
        sync::{Arc, Mutex},
    },
};

/// Host-authorized editable component target in Studio.
#[derive(Clone)]
pub struct TargetGrant {
    pub app: &'static str,
    pub component: &'static str,
    pub copy: ReviewCopy,
}

fn default_targets() -> Vec<TargetGrant> {
    vec![
        TargetGrant {
            app: "files",
            component: "file-line",
            copy: ReviewCopy::new("file sizes", "Checked views", "Size visible", "Size hidden"),
        },
        TargetGrant {
            app: "inbox",
            component: "message-line",
            copy: ReviewCopy::new(
                "message times",
                "Checked views",
                "Time visible",
                "Time hidden",
            ),
        },
    ]
}

struct Pending {
    pick: Pick,
    ticket: String,
    original: Spec,
    candidate: Spec,
    reverse: bool,
    sample: Value,
    answer: String,
}

#[derive(Default)]
struct History {
    current: Spec,
    previous: Vec<Spec>,
}

struct TargetSlot {
    grant: TargetGrant,
    history: History,
}

struct Session {
    reviewer: Reviewer,
    model: Option<PathBuf>,
    default_app: &'static str,
    targets: BTreeMap<&'static str, TargetSlot>,
    pending: Option<Pending>,
    seq: u64,
}

impl Session {
    fn reply(&self, app: &str, phase: &str, answer: &str) -> Value {
        let mut undo = Map::new();
        let mut body = Map::new();
        for (&name, slot) in &self.targets {
            undo.insert(name.into(), json!(!slot.history.previous.is_empty()));
            body.insert(name.into(), slot.history.current.json());
        }
        let can_undo_app = undo.get(app).cloned().unwrap_or(json!(false));
        body.insert("phase".into(), json!(phase));
        body.insert("app".into(), json!(app));
        body.insert("answer".into(), json!(answer));
        body.insert("seq".into(), json!(self.seq));
        body.insert(
            "mode".into(),
            json!(if self.model.is_some() {
                "model"
            } else {
                "local"
            }),
        );
        body.insert("undo".into(), can_undo_app);
        body.insert("canUndo".into(), Value::Object(undo));
        body.insert("reverse".into(), json!(false));
        Value::Object(body)
    }

    fn receive(&mut self, msg: Value) -> Value {
        self.seq += 1;
        let app = msg["app"]
            .as_str()
            .and_then(|name| self.targets.get(name).map(|slot| slot.grant.app))
            .unwrap_or(self.default_app);
        self.handle(&msg)
            .unwrap_or_else(|reason| self.reply(app, "error", &reason))
    }

    fn handle(&mut self, msg: &Value) -> Result<Value, String> {
        let op = msg["op"].as_str().ok_or("Missing operation")?;
        let pending = self.pending.take();
        let app_name = msg["app"].as_str().ok_or("Unknown app")?;
        let (grant, current, can_undo_last) = {
            let slot = self.targets.get(app_name).ok_or("Unknown app")?;
            (
                slot.grant.clone(),
                slot.history.current,
                slot.history.previous.last().copied(),
            )
        };
        let app = grant.app;
        if op == "status" {
            return Ok(self.reply(app, "ready", "Select a row to inspect it."));
        }
        let width = msg["width"]
            .as_u64()
            .filter(|n| (180..=420).contains(n))
            .ok_or("Unsupported width")?;
        let id = msg["id"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 128)
            .ok_or("Select a row first")?;
        let pick = Pick {
            app,
            component: grant.component,
            id: id.into(),
            width: width as u32,
        };
        let pending = || {
            pending
                .filter(|p| p.pick == pick && p.original == current && msg["ticket"] == p.ticket)
                .ok_or("Review expired. Preview again.")
        };
        if matches!(op, "approve" | "decline") {
            let change = pending()?;
            if op == "decline" {
                return Ok(self.reply(app, "declined", "Discarded the preview. Source unchanged."));
            }
            self.reviewer.review(
                &pick,
                current,
                change.candidate,
                change.reverse,
                &grant.copy,
                Some(change.sample),
            )?;
            let history = &mut self.targets.get_mut(app).ok_or("Unknown app")?.history;
            history.current = change.candidate;
            if change.reverse {
                history.previous.pop();
                return Ok(self.reply(app, "undone", "Restored the previous Luau component."));
            }
            if history.previous.len() >= 32 {
                history.previous.remove(0);
            }
            history.previous.push(current);
            return Ok(self.reply(app, "applied", "Saved the component in this session."));
        }
        let mut reverse = op == "undo";
        let (answer, candidate) = match op {
            "sample" => {
                let change = pending()?;
                reverse = change.reverse;
                (change.answer, Some(change.candidate))
            },
            "undo" => (
                "Review the previous layout with your current selection.".into(),
                Some(can_undo_last.ok_or("Nothing to undo")?),
            ),
            "preview" => (
                "Review these properties for all rows.".into(),
                Some(Spec::from_json(&msg["spec"])?),
            ),
            "ask" => {
                let line = self.reviewer.verify(pick.clone(), current)?;
                let (mut reply, candidate) = edit::plan(
                    &current,
                    msg["request"].as_str().ok_or("Missing request")?,
                    pick.width,
                    self.model.as_deref(),
                )?;
                if candidate.is_none()
                    && let Some(site) = line
                {
                    reply.push_str(&format!(" Live width rule at main.luau line {site}."));
                }
                (reply, candidate)
            },
            _ => return Err("Unknown command".into()),
        };
        let Some(candidate) = candidate else {
            return Ok(self.reply(app, "answer", &answer));
        };
        let (before, after) = (current.source(), candidate.source());
        if before == after {
            return Ok(self.reply(app, "answer", "No change to review."));
        }
        let (sample, _) =
            self.reviewer
                .review(&pick, current, candidate, reverse, &grant.copy, None)?;
        let ticket = self.seq.to_string();
        let mut reply = self.reply(app, "preview", &answer);
        reply["ticket"] = json!(ticket);
        reply["reverse"] = json!(reverse);
        reply["candidate"] = candidate.json();
        reply["before"] = json!(before);
        reply["after"] = json!(after);
        reply["sample"] = sample.clone();
        self.pending = Some(Pending {
            sample,
            answer,
            pick,
            ticket,
            original: current,
            candidate,
            reverse,
        });
        Ok(reply)
    }
}

// Provider restarts within the same private window retain its edit history.
// Only provider workers ever acquire this mutex.
#[derive(Clone)]
pub struct Studio(Arc<Mutex<Session>>);

impl Studio {
    pub fn new(reviewer: Reviewer, model: Option<PathBuf>) -> Self {
        Self::with_targets(reviewer, model, default_targets())
    }

    pub fn with_targets(
        reviewer: Reviewer,
        model: Option<PathBuf>,
        grants: Vec<TargetGrant>,
    ) -> Self {
        let default_app = grants.first().map_or("files", |g| g.app);
        let targets = grants
            .into_iter()
            .map(|grant| {
                (grant.app, TargetSlot {
                    grant,
                    history: History::default(),
                })
            })
            .collect();
        Self(Arc::new(Mutex::new(Session {
            reviewer,
            model,
            default_app,
            targets,
            pending: None,
            seq: 0,
        })))
    }
}

impl Native for Studio {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let mut session = self.0.lock().map_err(|_| "Studio is unavailable")?;
        let app = session.default_app;
        host.publish_json(&session.receive(json!({"app":app,"op":"status"})));
        Ok(())
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if from == SHELL
            && let Ok(mut session) = self.0.lock()
        {
            host.publish_json(&session.receive(to_json(&message)));
        }
    }
}
