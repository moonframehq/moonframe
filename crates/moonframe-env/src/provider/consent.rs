//! Mods can request a prompt. The only reply path is a one-shot callback
//! passed directly to the native host. No keyring lock spans user input.

use {
    super::{Env, Scope, Value, answer_to, json},
    crate::GpgKey,
    moonframe_providers::{Handle, Origin},
    std::{
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

/// All text is prepared on the provider thread. Only the native host ever
/// receives the review bytes.
#[derive(PartialEq, Eq)]
pub struct Question {
    pub title: &'static str,
    pub action: &'static str,
    pub note: &'static str,
    /// Bytes to inspect line by line: a commit to sign.
    pub rows: Vec<String>,
    /// What a question about a key names, each shown whole and escaped.
    pub fields: Vec<(&'static str, String)>,
    /// Public request identifier, never proof of approval.
    pub commit: Option<u64>,
}

impl Question {
    pub(super) fn key(action: &'static str, note: &'static str, key: &GpgKey) -> Self {
        Self {
            title: "Agent signing key",
            action,
            note,
            rows: Vec::new(),
            fields: vec![field("Email", &key.email), field("Key", &key.fingerprint)],
            commit: None,
        }
    }

    pub(super) fn scope(mut self, name: &str, scope: &Scope, within: Option<&str>) -> Self {
        let given = match scope {
            Scope::Agents(names) => field("Agents", &names.join(", ")),
            Scope::Everywhere => field("Given to", "All agents in every folder"),
            Scope::Folder(_) => field("Folder and below", within.unwrap_or_default()),
        };
        self.fields.extend([field("Variable", name), given]);
        self
    }
}

pub(super) fn field(label: &'static str, value: &str) -> (&'static str, String) {
    (label, rows(value.as_bytes()).concat())
}

/// ASCII with explicit line endings, backslashes, control and non-ASCII
/// bytes. Visual wrapping never splits an escape or discards input.
pub(super) fn rows(data: &[u8]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for &byte in data {
        let escaped = byte.escape_ascii();
        if line.len() + escaped.len() > 72 {
            lines.push(std::mem::take(&mut line));
        }
        line.extend(escaped.map(char::from));
        if byte == b'\n' {
            lines.push(std::mem::take(&mut line));
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

pub struct SigningPrompt {
    pub question: Arc<Question>,
    pub deadline: Instant,
    pub finish: Box<dyn FnOnce(bool) + Send>,
}

pub(super) struct Waiting {
    question: Arc<Question>,
    answer: mpsc::Receiver<bool>,
    deadline: Instant,
    message: Value,
    from: String,
    origin: Origin,
}

impl Waiting {
    pub(super) fn left(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }
}

/// Recreate the proposed change under the storage lock after approval.
/// A changed key, resolved folder or scope requires a new confirmation.
#[derive(Default)]
pub(super) struct Gate {
    asked: Option<Question>,
    allowed: Option<Arc<Question>>,
}

impl Gate {
    pub(super) fn check(&mut self, question: Question) -> Result<(), String> {
        if let Some(allowed) = &self.allowed {
            return if **allowed == question {
                Ok(())
            } else {
                Err("Signing settings changed. Try again.".into())
            };
        }
        self.asked = Some(question);
        Err("Awaiting confirmation".into())
    }
}

impl Env {
    pub(crate) fn request(&mut self, host: &Handle, from: &str, message: Value) -> Option<Value> {
        let mut gate = Gate::default();
        let result = self.process(&message, &mut gate);
        let Some(question) = gate.asked else {
            return result;
        };
        let fail = |error: &str| Some(answer_to(&message, json!({"error":error})));
        let Some(show) = self.show else {
            return fail("No native signing dialog is available");
        };
        if self.waiting.is_some() {
            return fail("Finish the open signing dialog first");
        }
        let budget = match question.commit {
            Some(id) => self.pending.iter().find(|p| p.id == id)?.left(),
            None => crate::gpg::REVIEW,
        };
        let deadline = Instant::now() + budget;
        let question = Arc::new(question);
        let (send, answer) = mpsc::channel();
        let wake = host.clone();
        self.waiting = Some(Waiting {
            question: question.clone(),
            answer,
            deadline,
            message,
            from: from.to_owned(),
            origin: host.origin(),
        });
        show(SigningPrompt {
            question,
            deadline,
            finish: Box::new(move |approved| {
                let _ = send.send(approved);
                wake.wake();
            }),
        });
        None
    }

    pub(crate) fn finish_prompt(&mut self, host: &Handle) {
        let Some(waiting) = &self.waiting else {
            return;
        };
        let yes = match waiting.answer.try_recv() {
            Err(mpsc::TryRecvError::Empty) if !waiting.left().is_zero() => return,
            Ok(true) => !waiting.left().is_zero(),
            _ => false,
        };
        let Some(waiting) = self.waiting.take() else {
            return;
        };
        let Waiting {
            question,
            message,
            from,
            origin,
            ..
        } = waiting;
        let result = if let Some(id) = question.commit {
            self.decide_commit(id, yes)
        } else if !yes {
            Some(answer_to(
                &message,
                json!({"error":"Signing action cancelled","cancelled":true}),
            ))
        } else {
            self.process(&message, &mut Gate {
                asked: None,
                allowed: Some(question),
            })
        };
        if let Some(answer) = result.and_then(|v| moonframe_providers::from_json(&v).ok()) {
            host.send_to_origin(origin, &from, answer);
        }
    }

    #[cfg(test)]
    pub(crate) fn manage(&mut self, message: &Value) -> Option<Value> {
        self.process(message, &mut Gate::default())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_byte_is_inspectable_even_after_an_overlong_line() {
        let mut data = vec![b'a'; 5100];
        data.extend_from_slice(b"\nTrailer: caf\xe9\r\n\\x41\n");
        let lines = super::rows(&data);
        assert!(lines.iter().all(|line| line.len() <= 72));
        assert_eq!(
            lines.concat(),
            format!(r"{}\nTrailer: caf\xe9\r\n\\x41\n", "a".repeat(5100))
        );
    }
}
