//! `{ poke = id, text, by }`: wakes a chat for a plugin the user allowed to
//! (`chats.poke`), under its name; the shell passes it on. Its agent reads
//! `text` as a message that is not the user's (moonframe-chat-view's `poke`),
//! after the turn it is in, if any. The chat's mode still decides what asks.
//!
//! One poke waits in a chat at a time, and after [`MOST`] in a row it takes no
//! more until the user writes there: two agents can't keep each other at work.
//! One that slept through the app being closed is started again; one that
//! ended otherwise is the user's to resume.

use {
    crate::{
        Chat, Chats, Phase, bang, commands::typed, lock, recording, send_command, wake::ASLEEP,
    },
    herdr_chat_protocol::{Command, CommandId, EntryId, EntryKind, Transcript},
    moonframe_chat_view::{
        auto::{Sender, told},
        poke::{poke, poked},
    },
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::collections::HashMap,
};

/// Pokes in a row before the user has to write.
const MOST: usize = 5;
/// The longest one, in bytes: the app lets fewer characters through.
const MAX_TEXT: usize = 4096;

/// What a command sent to a chat means for poke tracking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Note {
    None,
    Poke,
    UserPrompt,
}

/// Classifies a command before it is moved into the writer or held queue.
pub(crate) fn classify(command: &Command) -> Note {
    let Command::Prompt { text, .. } = command else {
        return Note::None;
    };
    if bang::is_slash_command(text) {
        return Note::None;
    }
    if poked(text).0.is_some() {
        Note::Poke
    } else if told(text).0 == Some(Sender::Auto) {
        Note::None
    } else {
        Note::UserPrompt
    }
}

/// Copyable snapshot of what a chat's transcript tells us about pokes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Summary {
    known: bool,
    last_user: Option<EntryId>,
    last_poke: Option<EntryId>,
    pokes_after_user: usize,
    has_queued_poke: bool,
}

impl Summary {
    pub(crate) fn of(chat: Option<&Transcript>) -> Self {
        let Some(chat) = chat else {
            return Self::default();
        };
        let mut last_user = None;
        let mut last_poke = None;
        let mut pokes_after_user = 0;
        let mut counting = true;
        for entry in chat.entries.iter().rev() {
            let EntryKind::User { text, guest, .. } = &entry.kind else {
                continue;
            };
            if guest.is_none() && poked(text).0.is_some() {
                if last_poke.is_none() {
                    last_poke = Some(entry.id);
                }
                if counting {
                    pokes_after_user += 1;
                }
            } else if guest.is_none() && told(text).0 != Some(Sender::Auto) {
                if last_user.is_none() {
                    last_user = Some(entry.id);
                }
                counting = false;
                if last_poke.is_some() {
                    break;
                }
            }
        }
        let has_queued_poke = chat
            .queued
            .iter()
            .any(|queued| queued.guest.is_none() && poked(&queued.text).0.is_some());
        Self {
            known: true,
            last_user,
            last_poke,
            pokes_after_user,
            has_queued_poke,
        }
    }
}

/// A poke accepted and sent, waiting to appear in the chat's transcript.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InFlight {
    command: CommandId,
    /// Whether `baseline_poke` came from a loaded transcript.
    baseline_known: bool,
    /// Newest poke entry id in `transcript` when this poke was accepted.
    baseline_poke: Option<EntryId>,
}

/// Per-chat poke limits state: keeps accepted pokes counted even before the
/// transcript catches up or after old entries are trimmed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Record {
    count: usize,
    has_baseline: bool,
    last_user: Option<EntryId>,
    in_flight: Option<InFlight>,
}

/// Pokes sent to each chat in a row as of the last one, plus any in-flight poke
/// not yet reflected in the transcript.
#[derive(Default)]
pub(crate) struct Pokes(HashMap<String, Record>);

fn newer(now: Option<EntryId>, baseline: Option<EntryId>) -> bool {
    match (now, baseline) {
        (Some(now), Some(base)) => now.0 > base.0,
        (Some(_), None) => true,
        _ => false,
    }
}

impl Pokes {
    /// Establishes the pre-poke baseline when an initial `Snapshot` arrives for
    /// a chat whose transcript was not yet loaded when an in-flight poke was
    /// accepted (e.g. an asleep or reconnecting chat).
    pub(crate) fn observe_snapshot(&mut self, id: &str, summary: Summary) {
        if !summary.known {
            return;
        }
        let Some(record) = self.0.get_mut(id) else {
            return;
        };
        if let Some(flight) = record.in_flight.as_mut()
            && !flight.baseline_known
        {
            flight.baseline_known = true;
            flight.baseline_poke = summary.last_poke;
            record.count = summary.pokes_after_user + 1;
            record.last_user = summary.last_user;
            record.has_baseline = true;
            if summary.has_queued_poke {
                record.in_flight = None;
            }
            return;
        }
        self.observe(id, summary);
    }

    /// Reconciles tracked in-flight pokes and user-message resets against the
    /// chat's latest transcript summary.
    pub(crate) fn observe(&mut self, id: &str, summary: Summary) {
        if !summary.known {
            return;
        }
        let Some(record) = self.0.get_mut(id) else {
            return;
        };
        if let Some(flight) = record.in_flight {
            let landed = summary.has_queued_poke
                || newer(summary.last_poke, flight.baseline_poke)
                || (record.has_baseline && newer(summary.last_user, record.last_user));
            if landed {
                record.in_flight = None;
            }
        }
        if !record.has_baseline {
            record.last_user = summary.last_user;
            record.has_baseline = true;
        } else if newer(summary.last_user, record.last_user) {
            record.last_user = summary.last_user;
            record.count = summary.pokes_after_user;
            record.in_flight = None;
        }
    }

    /// Updates tracking when a command is accepted by `send_command`.
    pub(crate) fn note(&mut self, id: &str, command: CommandId, note: Note, summary: Summary) {
        match note {
            Note::None => {},
            Note::UserPrompt => {
                self.0.remove(id);
            },
            Note::Poke => {
                self.observe(id, summary);
                let count = in_a_row(summary, self.0.get(id).copied());
                let record = self.0.entry(id.to_owned()).or_default();
                record.count = count + 1;
                if summary.known {
                    record.has_baseline = true;
                    record.last_user = summary.last_user;
                }
                record.in_flight = Some(InFlight {
                    command,
                    baseline_known: summary.known,
                    baseline_poke: summary.last_poke,
                });
            },
        }
    }

    /// Clears a pending poke that was rejected or dropped before delivery.
    pub(crate) fn rejected(&mut self, id: &str, command: CommandId) {
        let Some(record) = self.0.get_mut(id) else {
            return;
        };
        if record.in_flight.is_some_and(|f| f.command == command) {
            record.in_flight = None;
            record.count = record.count.saturating_sub(1);
        }
    }

    /// Drops poke tracking when a chat is closed.
    pub(crate) fn forget(&mut self, id: &str) {
        self.0.remove(id);
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.0.clear();
    }
}

/// How many pokes `summary` got since the user last wrote, accounting for
/// accepted pokes not yet in the transcript and trimmed older entries.
fn in_a_row(summary: Summary, kept: Option<Record>) -> usize {
    let Some(record) = kept else {
        return summary.pokes_after_user;
    };
    if summary.known && record.has_baseline && newer(summary.last_user, record.last_user) {
        return summary.pokes_after_user;
    }
    summary.pokes_after_user.max(record.count)
}

/// Whether a poke already waits in `chat`, including one sent to a live writer
/// whose transcript update has not arrived yet.
fn waits(chat: &Chat, record: Option<Record>) -> bool {
    let is_poke = |text: &str| poked(text).0.is_some();
    let held = chat.held.iter().any(|(_, command)| match command {
        Command::Prompt { text, .. } => is_poke(text),
        _ => false,
    });
    let mut queued = chat.transcript.iter().flat_map(|chat| &chat.queued);
    held || queued.any(|queued| queued.guest.is_none() && is_poke(&queued.text))
        || record.is_some_and(|record| record.in_flight.is_some())
}

impl Chats {
    pub(crate) fn poke(
        &mut self,
        host: &Handle,
        from: &str,
        message: &Value,
    ) -> Result<Option<Value>, String> {
        let text = |key: &str| message.get(key).and_then(Value::as_str).unwrap_or_default();
        let (id, words, by) = (text("poke"), text("text"), text("by"));
        if words.trim().is_empty() || words.len() > MAX_TEXT || by.is_empty() {
            return Err("say who pokes, and what".to_owned());
        }
        let owner = crate::owner(from);
        let asleep = {
            let mut state = lock(&self.state);
            let summary = {
                let chat = (state.chat(id))
                    .filter(|chat| chat.owner == owner && chat.agent != recording::AGENT)
                    .ok_or("no such chat")?;
                Summary::of(chat.transcript.as_ref())
            };
            state.pokes.observe(id, summary);
            let record = state.pokes.0.get(id).copied();
            let chat = (state.chat(id))
                .filter(|chat| chat.owner == owner && chat.agent != recording::AGENT)
                .ok_or("no such chat")?;
            if chat.fresh {
                return Err("the user has not written in that chat yet".to_owned());
            }
            if waits(chat, record) {
                return Err("a poke waits in that chat already".to_owned());
            }
            let count = in_a_row(summary, record);
            if count >= MOST {
                return Err(format!(
                    "that chat was poked {count} times since the user last wrote in it: it \
                     takes no more until they do"
                ));
            }
            match &chat.phase {
                Phase::Ended(why) if why == ASLEEP => true,
                Phase::Ended(_) | Phase::Failed(_) => {
                    return Err("that chat has ended: the user can resume it".to_owned());
                },
                _ => false,
            }
        };
        if asleep {
            self.resume(host, owner, id)?;
        }
        let mut state = lock(&self.state);
        let command = typed(poke(by, words), Vec::new());
        let reply = message.get("id").cloned().unwrap_or_else(|| json!("poke"));
        send_command(&mut state, from, id, command, (reply, "poke"))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::tests::{chats, message, replies},
        herdr_chat_protocol::Entry,
        moonframe_chat_view::auto::tell,
        moonframe_providers::Native,
    };

    const SETTINGS: &str =
        r#"{ "starters": ["shell"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#;

    fn said(texts: &[String]) -> Transcript {
        let mut chat = Transcript::new("Claude");
        for (text, id) in texts.iter().zip(1..) {
            chat.entries.push(Entry {
                id: EntryId(id),
                kind: EntryKind::User {
                    text: text.clone(),
                    files: 0,
                    note: None,
                    guest: None,
                },
            });
        }
        chat
    }

    #[test]
    fn pokes_count_until_the_user_writes() {
        let (go, one) = ("Go".to_owned(), poke("forum", "Done?"));
        let auto = tell(Sender::Auto, "Next");
        let two = [go.clone(), one.clone(), auto, one.clone()];
        assert_eq!(in_a_row(Summary::of(Some(&said(&two))), None), 2);
        let after_five = Some(Record {
            count: 5,
            has_baseline: true,
            last_user: None,
            in_flight: None,
        });
        assert_eq!(
            in_a_row(
                Summary::of(Some(&said(&[one.clone(), go.clone()]))),
                after_five
            ),
            0
        );
        // Where the row began may be gone from a long chat.
        let four = Some(Record {
            count: 4,
            has_baseline: true,
            last_user: None,
            in_flight: None,
        });
        assert_eq!(in_a_row(Summary::of(Some(&said(&[one]))), four), 4);
        assert_eq!(
            in_a_row(
                Summary::of(None),
                Some(Record {
                    count: 3,
                    ..Record::default()
                })
            ),
            3
        );
        // A stale transcript still showing the earlier user prompt keeps the accepted count.
        let pending = Some(Record {
            count: 5,
            has_baseline: true,
            last_user: Some(EntryId(1)),
            in_flight: None,
        });
        assert_eq!(in_a_row(Summary::of(Some(&said(&[go]))), pending), 5);
    }

    #[test]
    fn a_chat_takes_one_poke_at_a_time_and_five_in_a_row() {
        let dir = tempfile::tempdir().unwrap();
        let (mut chats, host, seen) = chats(dir.path(), SETTINGS);
        let shell = "shell".to_owned();
        let cwd = dir.path().display().to_string();
        let chat = Chat::starting("a".to_owned(), shell, "claude".to_owned(), cwd);
        lock(&chats.state).chats.push(chat);
        let ask = r#"{ "poke": "a", "text": "Done?", "by": "forum", "id": "p" }"#;
        let send_poke = |chats: &mut Chats, from: &str, ask: &str| {
            let before = replies(&seen).len();
            chats.receive(&host, from, message(ask));
            replies(&seen).split_off(before)
        };
        // Accepted pokes wait for the chat program's Ack/refusal, preserving id and action.
        assert!(send_poke(&mut chats, "shell", ask).is_empty());
        {
            let state = lock(&chats.state);
            let (_, Command::Prompt { text, .. }) = &state.chat("a").unwrap().held[0] else {
                panic!("no prompt is held");
            };
            assert_eq!(poked(text), (Some("forum"), "Done?"));
            let pending = state.pending.values().next().unwrap();
            assert_eq!(pending.action, "poke");
            assert_eq!(pending.reply, json!("p"));
        }
        let twice = send_poke(&mut chats, "shell", ask).pop().unwrap();
        assert!(twice["error"].as_str().unwrap().contains("waits"));
        let mut entries = vec!["Go".to_owned()];
        for _ in 1..MOST {
            entries.push(poke("forum", "Done?"));
            let mut state = lock(&chats.state);
            let chat = state.chat_mut("a").unwrap();
            chat.held.clear();
            chat.transcript = Some(said(&entries));
            drop(state);
            assert!(send_poke(&mut chats, "shell", ask).is_empty());
        }
        entries.push(poke("forum", "Done?"));
        {
            let mut state = lock(&chats.state);
            let chat = state.chat_mut("a").unwrap();
            chat.held.clear();
            chat.transcript = Some(said(&entries));
        }
        let more = send_poke(&mut chats, "shell", ask).pop().unwrap();
        assert!(more["error"].as_str().unwrap().contains("5 times"));

        // Only the shell passes one on, and never to a chat the user ended.
        assert_eq!(
            send_poke(&mut chats, "window-1", ask).pop().unwrap()["ok"],
            false
        );
        {
            let mut state = lock(&chats.state);
            state.pokes.clear();
            let chat = state.chat_mut("a").unwrap();
            chat.transcript = Some(said(&["Go".to_owned()]));
            chat.phase = Phase::Ended("closed".to_owned());
        }
        let ended = send_poke(&mut chats, "shell", ask).pop().unwrap();
        assert!(ended["error"].as_str().unwrap().contains("has ended"));
        let none = ask.replace("\"a\"", "\"b\"");
        assert_eq!(
            send_poke(&mut chats, "shell", &none).pop().unwrap()["error"],
            "no such chat"
        );
    }

    #[test]
    fn in_flight_pokes_to_a_live_writer_enforce_wait_and_count_limits() {
        let dir = tempfile::tempdir().unwrap();
        let (mut chats, host, seen) = chats(dir.path(), SETTINGS);
        let ((_, writer), _server) = crate::connection::pair();
        let mut chat = Chat::starting(
            "a".to_owned(),
            "shell".to_owned(),
            "claude".to_owned(),
            dir.path().display().to_string(),
        );
        chat.phase = Phase::Live;
        chat.fresh = false;
        chat.writer = Some(writer);
        chat.transcript = Some(said(&["Go".to_owned()]));
        lock(&chats.state).chats.push(chat);
        let ask = r#"{ "poke": "a", "text": "Done?", "by": "forum", "id": "p" }"#;
        let send_poke = |chats: &mut Chats, ask: &str| {
            let before = replies(&seen).len();
            chats.receive(&host, "shell", message(ask));
            replies(&seen).split_off(before)
        };
        // First poke goes straight to the writer: held is empty and transcript is still stale.
        assert!(send_poke(&mut chats, ask).is_empty());
        assert!(lock(&chats.state).chat("a").unwrap().held.is_empty());
        // A second poke before the transcript catches up is blocked as waiting.
        let burst = send_poke(&mut chats, ask).pop().unwrap();
        assert!(burst["error"].as_str().unwrap().contains("waits"));
        // Refusing the in-flight poke reports the failure under action "poke" and frees the slot.
        let pending_id = *lock(&chats.state).pending.keys().next().unwrap();
        lock(&chats.state).refuse(&host, pending_id, "busy");
        let failed = replies(&seen).pop().unwrap();
        assert_eq!(failed["action"], "poke");
        assert_eq!(failed["reply"], "p");
        assert_eq!(failed["ok"], false);
        assert_eq!(failed["error"], "busy");
        assert!(send_poke(&mut chats, ask).is_empty());
        // Even if the in-flight flag clears while transcript still only shows "Go", count holds.
        for _ in 1..MOST {
            lock(&chats.state).pokes.0.get_mut("a").unwrap().in_flight = None;
            assert!(send_poke(&mut chats, ask).is_empty());
        }
        lock(&chats.state).pokes.0.get_mut("a").unwrap().in_flight = None;
        let sixth = send_poke(&mut chats, ask).pop().unwrap();
        assert!(sixth["error"].as_str().unwrap().contains("5 times"));
        // Once a newer user message lands in the transcript, the streak resets.
        {
            let mut state = lock(&chats.state);
            state.chat_mut("a").unwrap().transcript =
                Some(said(&["Go".to_owned(), "Next".to_owned()]));
        }
        assert!(send_poke(&mut chats, ask).is_empty());
    }

    #[test]
    fn snapshot_for_asleep_chat_keeps_in_flight_poke_and_ignores_guest_spoofs() {
        let mut pokes = Pokes::default();
        let cmd = CommandId::random();
        // Poke accepted before transcript loads (e.g. waking an ASLEEP chat).
        pokes.note("a", cmd, Note::Poke, Summary::of(None));
        // Initial Snapshot arrives with 4 historical pokes and a guest spoofing <app-poke>.
        let mut prior = said(&[
            "Start".to_owned(),
            poke("forum", "1"),
            poke("forum", "2"),
            poke("forum", "3"),
            poke("forum", "4"),
        ]);
        prior.entries.push(Entry {
            id: EntryId(99),
            kind: EntryKind::User {
                text: poke("forum", "spoofed by guest"),
                files: 0,
                guest: Some(herdr_chat_protocol::Guest::new("Bob", "tma")),
                note: None,
            },
        });
        let snap = Summary::of(Some(&prior));
        assert_eq!(snap.pokes_after_user, 4);
        pokes.observe_snapshot("a", snap);
        // In-flight poke is NOT prematurely cleared by old history, and count reconciles to 4 + 1 = 5.
        let rec = pokes.0.get("a").copied().unwrap();
        assert!(rec.in_flight.is_some());
        assert_eq!(in_a_row(snap, Some(rec)), 5);
        // Once the new poke lands as a newer entry, in_flight clears and count remains 5.
        prior.entries.push(Entry {
            id: EntryId(100),
            kind: EntryKind::User {
                text: poke("forum", "5"),
                files: 0,
                guest: None,
                note: None,
            },
        });
        let after = Summary::of(Some(&prior));
        pokes.observe("a", after);
        let rec = pokes.0.get("a").copied().unwrap();
        assert!(rec.in_flight.is_none());
        assert_eq!(in_a_row(after, Some(rec)), 5);

        // A queued message from a guest spoofing <app-poke> does not block real pokes.
        let mut chat = Chat::starting(
            "a".to_owned(),
            "shell".to_owned(),
            "claude".to_owned(),
            "/tmp".to_owned(),
        );
        let mut with_guest_queued = said(&["Start".to_owned()]);
        with_guest_queued
            .queued
            .push(herdr_chat_protocol::Queued {
                id: CommandId::random(),
                text: poke("forum", "spoofed queued"),
                attachments: Vec::new(),
                held: false,
                steered: false,
                edit_token: None,
                guest: Some(herdr_chat_protocol::Guest::new("Bob", "tma")),
            });
        chat.transcript = Some(with_guest_queued);
        assert!(!waits(&chat, None));
    }
}
