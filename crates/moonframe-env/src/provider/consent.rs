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
    pub body: Body,
}

/// What the user approves, all of it shown and escaped.
#[derive(Debug, PartialEq, Eq)]
pub enum Body {
    /// Bytes to inspect line by line. The id is a public request
    /// identifier, never proof of approval.
    Commit { id: u64, rows: Vec<String> },
    /// What is done with a key, and who gets it.
    Key(Vec<Field>),
}

/// A label and its values, one a line: names joined into one text could
/// pass for others.
#[derive(Debug, PartialEq, Eq)]
pub struct Field {
    pub label: &'static str,
    pub values: Vec<String>,
}

impl Field {
    pub(super) fn new<'a>(label: &'static str, values: impl IntoIterator<Item = &'a str>) -> Self {
        let values = values.into_iter().map(escaped).collect();
        Self { label, values }
    }

    pub(super) fn given_to(scope: &Scope, within: Option<&str>) -> Self {
        match scope {
            Scope::Agents(names) => Self::new("Agents", names.iter().map(String::as_str)),
            Scope::Everywhere => Self::new("Given to", ["All agents in every folder"]),
            Scope::Folder(_) => Self::new("Chats in this folder and below", within),
        }
    }
}

/// How the native dialog ended. Only the user's own Cancel is a refusal: a
/// dialog that expired, or that no window could show, was never answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Approved,
    Cancelled,
    Unanswered,
}

impl Question {
    pub(super) fn key(
        action: &'static str,
        note: &'static str,
        key: &GpgKey,
        more: impl IntoIterator<Item = Field>,
    ) -> Self {
        Self {
            title: "GPG key for agents",
            action,
            note,
            body: Body::Key(
                [
                    Field::new("Email", [key.email.as_str()]),
                    Field::new("Fingerprint", [key.shown().as_str()]),
                ]
                .into_iter()
                .chain(more)
                .collect(),
            ),
        }
    }
}

fn escaped(text: &str) -> String {
    text.as_bytes().escape_ascii().to_string()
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

const UNANSWERED: &str = "The confirmation closed without an answer. Try again.";
const GONE: &str = "This commit is no longer waiting for approval. Commit again to be asked again.";

pub struct SigningPrompt {
    pub question: Arc<Question>,
    pub deadline: Instant,
    pub finish: Box<dyn FnOnce(Answer) + Send>,
}

pub(super) struct Waiting {
    question: Arc<Question>,
    answer: mpsc::Receiver<Answer>,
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
        let budget = match question.body {
            Body::Commit { id, .. } => self.pending.iter().find(|p| p.id == id)?.left(),
            Body::Key(_) => crate::gpg::REVIEW,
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
            finish: Box::new(move |answer| {
                let _ = send.send(answer);
                wake.wake();
            }),
        });
        None
    }

    pub(crate) fn finish_prompt(&mut self, host: &Handle) {
        let Some(waiting) = &self.waiting else {
            return;
        };
        let late = waiting.left().is_zero();
        let answer = match waiting.answer.try_recv() {
            Err(mpsc::TryRecvError::Empty) if !late => return,
            Ok(Answer::Approved) if late => Answer::Unanswered,
            Ok(answer) => answer,
            Err(_) => Answer::Unanswered,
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
        let result = match (&question.body, answer) {
            (Body::Commit { id, .. }, Answer::Approved) => self.sign_commit(*id),
            (Body::Commit { id, .. }, Answer::Cancelled) => {
                self.decline_commit(*id);
                None
            },
            (Body::Key(_), Answer::Approved) => self.process(&message, &mut Gate {
                asked: None,
                allowed: Some(question),
            }),
            (Body::Key(_), Answer::Cancelled) => {
                Some(answer_to(&message, json!({"cancelled":true})))
            },
            (Body::Commit { id, .. }, Answer::Unanswered) if !self.awaits(*id) => {
                Some(answer_to(&message, json!({"error":GONE})))
            },
            // Nothing was decided: a commit still waits, until its time is up.
            (_, Answer::Unanswered) => Some(answer_to(&message, json!({"error":UNANSWERED}))),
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
