//! A run as `app.acp` shows it, and as it is saved and restored.

use {
    super::{Allow, Run, Scope, Start, Status, Timing, Tool, Transcript, answers::named},
    serde_json::{Value, json},
    std::path::PathBuf,
};

impl Run {
    /// The run as `app.acp` shows it.
    pub(crate) fn to_json(&self) -> Value {
        let tools: Vec<Value> = self
            .tools
            .iter()
            .rev()
            .take(12)
            .rev()
            .map(|tool| {
                json!({ "id": tool.id, "title": tool.title, "kind": tool.kind, "status": tool.status, "ms": tool.duration() })
            })
            .collect();
        let plan: Vec<Value> = self
            .plan
            .iter()
            .take(30)
            .map(|(content, status)| json!({ "content": content, "status": status }))
            .collect();
        let question = self.question.as_ref().map(|question| {
            let options: Vec<Value> = question
                .options
                .iter()
                .map(|(id, name, kind)| json!({ "id": id, "name": name, "kind": kind }))
                .collect();
            json!({ "id": question.rpc, "title": question.title, "input": question.input, "options": options })
        });
        json!({
            "id": self.id,
            "owner": self.owner,
            "agent": self.agent.name,
            "agent_title": self.agent.title,
            "text": self.text,
            "thread": self.thread,
            // Where it works; none for a run saved before this was kept.
            "cwd": (!self.cwd.as_os_str().is_empty()).then_some(&self.cwd),
            "status": self.status.name(),
            "started": self.started,
            "finished": self.finished,
            "error": self.error,
            "stop_reason": self.stop_reason,
            "message": if self.message.is_empty() { Value::Null } else { json!(self.message) },
            "tools": tools,
            "tool_count": self.tool_count,
            "parts": self.transcript.to_json(|id| self.tools.iter().find(|tool| tool.id == id)),
            "agent_info": self.agent_info,
            "model": self.model,
            "plan": plan,
            "question": question,
            "warning": self.warning,
            "changed": self.post_run.changed(),
            "undone": self.post_run.undone(),
            "checking": self.post_run.checking(),
            "timing": self.timing.to_json(),
        })
    }

    /// A finished run as saved, to show again at the next launch.
    pub(crate) fn saved(&self) -> Value {
        let mut value = self.to_json();
        value["question"] = Value::Null;
        value["kept"] = json!(self.post_run.is_kept());
        value
    }

    /// A saved run back; one that was running when the app quit is stopped.
    pub(crate) fn restore(value: &Value) -> Option<Self> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        let agent = crate::agents::find(&text("agent")?)?;
        let mut run = Self::new(
            Start {
                id: text("id")?,
                owner: text("owner")?,
                request: Value::Null,
                agent,
                text: text("text").unwrap_or_default(),
                thread: text("thread"),
                prompt: String::new(),
                allow: Allow::Ask,
                expected_model: None,
                cwd: text("cwd").map(PathBuf::from).unwrap_or_default(),
                meta: None,
                installed: None,
                scope: Scope::default(),
                now: value.get("started").and_then(Value::as_u64).unwrap_or(0),
            },
            None,
        );
        run.status = Status::parse(&text("status").unwrap_or_default());
        run.finished = value
            .get("finished")
            .and_then(Value::as_u64)
            .or(Some(run.started));
        run.error = text("error");
        run.warning = text("warning");
        run.checked = true;
        // Stopped by the app quitting: what it left is noted at this launch.
        let kept = value.get("kept").and_then(Value::as_bool) != Some(false);
        let changed = value.get("changed").and_then(Value::as_bool) == Some(true);
        let undone = value.get("undone").and_then(Value::as_bool) == Some(true);
        run.post_run = if kept {
            super::PostRun::Kept {
                changed,
                checking: false,
                undo: if undone {
                    super::UndoState::Undone
                } else {
                    super::UndoState::Ready
                },
            }
        } else {
            super::PostRun::Unkept
        };
        run.stop_reason = text("stop_reason");
        run.message = text("message").unwrap_or_default();
        run.tool_count = value
            .get("tool_count")
            .and_then(Value::as_u64)
            .and_then(|count| usize::try_from(count).ok())
            .unwrap_or(0);
        run.agent_info = value
            .get("agent_info")
            .filter(|info| info.is_object())
            .cloned();
        run.model = text("model");
        run.timing = Timing::restore(value.get("timing"));
        let (transcript, tools) = Transcript::restore(value.get("parts"));
        run.transcript = transcript;
        run.tools.extend(tools);
        // Runs saved before transcripts: their last tool calls.
        for tool in value
            .get("tools")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let field = |key: &str| {
                tool.get(key)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned()
            };
            if run.tools.iter().any(|known| known.id == field("id")) {
                continue;
            }
            run.tools.push_back(Tool {
                id: field("id"),
                title: field("title"),
                kind: named(tool.get("kind")),
                status: named(tool.get("status")),
                paths: Vec::new(),
                command: None,
                targets: None,
                began: None,
                ended: None,
                ms: tool.get("ms").and_then(Value::as_u64),
            });
        }
        for entry in value
            .get("plan")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let field = |key: &str| {
                entry
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned()
            };
            run.plan.push((field("content"), field("status")));
        }
        Some(run)
    }

    /// Sends a post-verification reply for host-internal Tailor proposer runs
    /// once `keep_finished` and `verify` have settled (`changed`, `undone`, `warning`).
    pub(crate) fn notify_verified(&self, ok: bool, extra_warning: Option<&str>) {
        let Some(host) = self.host.as_ref().filter(|_| !self.owner.is_empty()) else {
            return;
        };
        let warning = self.warning.as_deref().or(extra_warning);
        let mut answer = json!({
            "reply": self.request,
            "action": "verified",
            "ok": ok && !self.post_run.undone(),
            "run": self.id,
            "changed": self.post_run.changed(),
            "undone": self.post_run.undone(),
        });
        if let Some(warning) = warning {
            answer["warning"] = json!(warning);
        }
        if let Ok(data) = moonframe_providers::from_json(&answer) {
            host.send(&self.owner, data);
        }
    }
}
