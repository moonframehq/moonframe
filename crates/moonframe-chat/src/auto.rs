//! Auto: a chat goes on by itself. As a turn ends, the first message its
//! agent suggests (moonframe-chat-view's `Suggestions`) is sent as the next
//! prompt, until the agent suggests none, which it is told to do once the
//! work is done or the next step is the user's to decide.
//!
//! Messages, from the chat's own starter:
//! - `{ auto = bool, chat, held? }` turns it on or off. On, it also starts
//!   over after a stop, and sends at once what the chat suggests then.
//! - `{ auto_hold = bool, chat }`: the user has something typed in the view
//!   that says so, or no longer. Nothing is sent while any view of the chat
//!   holds it, so each says so whether Auto is on or not: another may turn it
//!   on. A view no longer drawn lets go, and
//!   a window that closes takes its holds along. It is not answered.
//!
//! `app.chat.auto[chat]`, for a chat it is on in, is `{ state, step?, count,
//! limit, why? }`: `"watching"` (a turn runs or a question waits),
//! `"working"` on `step`, `"held"` by a draft, `"idle"` (nothing suggested)
//! or `"stopped"`, with `why` `"limit" "repeated" "cancelled" "failed"
//! "unsent"`. A prompt it sent has `auto` in its row.
//!
//! It is off until the user turns it on, and again after a relaunch. It
//! answers no question and allows nothing: the chat's mode still decides
//! what asks. It follows only an agent that was told of it, or suggestions
//! that were on screen as it was turned on, never a guest's turn, and stops
//! after [`MAX_STEPS`] prompts in a row, when a step suggests itself again,
//! and when a turn is stopped or fails. All but the switch is read from the
//! transcript, so every view of the chat agrees; the count is kept too, as
//! a long chat drops its oldest entries.
//!
//! It runs here and not in a view, so a chat goes on while another shows,
//! and one shown in two windows sends each step once.

use {
    crate::{Chats, Phase, State, lock, recording},
    herdr_chat_protocol::{Command, EntryKind, Status, Transcript, TurnEnd},
    moonframe_chat_view::{
        auto::{Sender, tell, told},
        poke::poked,
        suggestions, unframe,
    },
    moonframe_providers::native::Origin,
    serde_json::{Map, Value, json},
    std::{
        collections::{BTreeSet, HashMap},
        time::{Duration, Instant},
    },
};

/// Prompts sent in a row before the user is asked to carry on.
pub(crate) const MAX_STEPS: usize = 10;
/// How long a sent prompt may take to show in the chat.
const START: Duration = Duration::from_secs(30);

/// Auto in every chat.
#[derive(Debug, Default)]
pub(crate) struct Autos {
    /// The chats it is on in.
    on: HashMap<String, Auto>,
    /// The chats a draft holds, on or not, each with the view it is in.
    holds: BTreeSet<(String, View)>,
}

/// A view of a chat: its window, and its name, which two windows can share.
pub(crate) type View = (Origin, String);

impl Autos {
    pub(crate) fn on(&self, id: &str) -> bool {
        self.on.contains_key(id)
    }

    pub(crate) fn disable(&mut self, id: &str) {
        self.on.remove(id);
    }

    pub(crate) fn occupied(&self, id: &str) -> bool {
        self.on.contains_key(id) || self.holds(id)
    }

    fn hold(&mut self, chat: &str, view: View, held: bool) {
        let hold = (chat.to_owned(), view);
        if held {
            self.holds.insert(hold);
        } else {
            self.holds.remove(&hold);
        }
    }

    fn holds(&self, id: &str) -> bool {
        self.holds.iter().any(|(chat, _)| chat == id)
    }

    /// A prompt of the user's went to chat `id`, after the answer `entry`.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) fn answered(&mut self, id: &str, entry: Option<String>) {
        if let (Some(auto), Some(entry)) = (self.on.get_mut(id), entry) {
            auto.sent = Some((Sender::User, entry, Instant::now()));
        }
    }
}

/// Auto in one chat it is on in.
#[derive(Debug, Default)]
pub(crate) struct Auto {
    /// The newest entry as the user last turned it on: a stop before it is
    /// over, and steps before it no longer count.
    from: u64,
    /// The answer whose suggestions were on screen then.
    seen: Option<String>,
    /// The prompt on its way: who sent it, after which answer, and when.
    sent: Option<(Sender, String, Instant)>,
    /// Prompts sent in a row as of the last one: a long chat loses its
    /// oldest entries, and must not lose the count with them.
    count: usize,
    /// As last published.
    stage: Stage,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Watching,
    Working {
        step: String,
        count: usize,
    },
    Held,
    Idle,
    Stopped(&'static str),
}

impl Auto {
    fn new(transcript: Option<&Transcript>) -> Self {
        Self {
            from: transcript
                .and_then(|transcript| transcript.entries.last())
                .map_or(0, |entry| entry.id.0),
            seen: transcript.and_then(suggestions).map(|offer| offer.entry),
            ..Self::default()
        }
    }

    /// Where it stands, and the answer and message to send now, if any.
    /// `held`: a draft waits in some view of the chat.
    fn look(
        &self,
        chat: &Transcript,
        held: bool,
        now: Instant,
    ) -> (Stage, Option<(String, String)>) {
        // Its program will not end the turn it was in.
        if matches!(chat.status, Status::Failed { .. } | Status::Exited { .. }) {
            return (Stage::Stopped("failed"), None);
        }
        let (steps, last) = self.prompts(chat);
        let busy = chat.status != Status::Idle || chat.turn.is_some() || !chat.queued.is_empty();
        if busy || chat.read_only || !chat.permissions.is_empty() {
            let stage = match last {
                Some((Some(Sender::Auto), step)) if steps > 0 => Stage::Working {
                    step: step.to_owned(),
                    count: steps,
                },
                _ => Stage::Watching,
            };
            return (stage, None);
        }
        if let Some(why) = self.ended(chat) {
            return (Stage::Stopped(why), None);
        }
        let Some(offer) = suggestions(chat) else {
            return (Stage::Idle, None);
        };
        let Some(step) = offer.steps.into_iter().next() else {
            return (Stage::Idle, None);
        };
        if let Some((sender, entry, at)) = &self.sent
            && *entry == offer.entry
        {
            let stage = match sender {
                _ if now.saturating_duration_since(*at) >= START => Stage::Stopped("unsent"),
                Sender::User => Stage::Watching,
                Sender::Auto => Stage::Working {
                    step,
                    count: steps + 1,
                },
            };
            return (stage, None);
        }
        let heard = matches!(last, Some((Some(_), _)));
        // A command would do something other than what its words say.
        if step.starts_with('/') || !(heard || self.seen.as_ref() == Some(&offer.entry)) {
            return (Stage::Idle, None);
        }
        if steps > 0 && last.is_some_and(|(_, prompt)| prompt == step) {
            return (Stage::Stopped("repeated"), None);
        }
        if steps >= MAX_STEPS {
            return (Stage::Stopped("limit"), None);
        }
        if held {
            return (Stage::Held, None);
        }
        let stage = Stage::Working {
            step: step.clone(),
            count: steps + 1,
        };
        (stage, Some((offer.entry, step)))
    }

    /// How many prompts Auto sent since the user last wrote or turned it on,
    /// and the newest prompt with who sent it.
    fn prompts<'a>(&self, chat: &'a Transcript) -> (usize, Option<(Option<Sender>, &'a str)>) {
        let mut prompts = chat.entries.iter().rev().filter_map(|entry| {
            let EntryKind::User { text, guest, .. } = &entry.kind else {
                return None;
            };
            // A guest's words are not the user's, whatever they begin with,
            // nor are a plugin's that woke the chat.
            let other = guest.is_some() || poked(text).0.is_some();
            let sender = told(text).0.filter(|_| !other);
            Some((entry.id.0, sender, other, unframe(text).1))
        });
        let mut last = None;
        let mut steps = 0;
        let mut whole = false;
        for (id, sender, guest, text) in prompts.by_ref() {
            last = last.or(Some((sender, text)));
            if id <= self.from {
                whole = true;
                break;
            }
            match sender {
                Some(Sender::Auto) => steps += 1,
                _ if guest => {},
                _ => {
                    whole = true;
                    break;
                },
            }
        }
        // Without where the row began, some of it may be gone.
        (
            if whole {
                steps
            } else {
                steps.max(self.count)
            },
            last,
        )
    }

    /// Why the last turn ended, when that stops Auto.
    fn ended(&self, chat: &Transcript) -> Option<&'static str> {
        let turn = chat
            .entries
            .iter()
            .rev()
            .take_while(|entry| entry.id.0 > self.from)
            .take_while(|entry| !matches!(entry.kind, EntryKind::User { .. }))
            .find_map(|entry| match &entry.kind {
                EntryKind::Turn(summary) => Some(&summary.end),
                _ => None,
            })?;
        match turn {
            TurnEnd::Cancelled => Some("cancelled"),
            TurnEnd::Failed | TurnEnd::Limit | TurnEnd::Refused => Some("failed"),
            TurnEnd::Done | TurnEnd::Other => None,
        }
    }

    fn shared(&self) -> Value {
        let (state, step, count, why) = match &self.stage {
            Stage::Watching => ("watching", None, 0, None),
            Stage::Working { step, count } => ("working", Some(step), *count, None),
            Stage::Held => ("held", None, 0, None),
            Stage::Idle => ("idle", None, 0, None),
            Stage::Stopped(why) => ("stopped", None, 0, Some(why)),
        };
        json!({ "state": state, "step": step, "count": count, "limit": MAX_STEPS, "why": why })
    }
}

/// `app.chat.auto`.
pub(crate) fn shared(state: &State) -> Value {
    let chats: Map<String, Value> = state
        .autos
        .on
        .iter()
        .map(|(chat, auto)| (chat.clone(), auto.shared()))
        .collect();
    Value::Object(chats)
}

/// `command` to chat `id`: while Auto is on, a prompt of the user's goes
/// with what its agent hears about Auto, and in place of what was suggested
/// before it: the answer that suggested it, for [`Autos::answered`] once the
/// prompt is sent. A `/` command stays as it is, and so do a recording's
/// prompts, whose words are its keys.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn mark(state: &State, id: &str, mut command: Command) -> (Command, Option<String>) {
    let mut answered = None;
    if state.autos.on.contains_key(id)
        && let Some(chat) = state.chat(id)
        && let Command::Prompt { text, .. } = &mut command
    {
        let offer = chat.transcript.as_ref().and_then(suggestions);
        answered = offer.map(|offer| offer.entry);
        if !text.starts_with('/') && poked(text).0.is_none() && chat.agent != recording::AGENT {
            *text = tell(Sender::User, text);
        }
    }
    (command, answered)
}

impl Chats {
    /// Takes what a view says of its draft, and a window's closing: news that
    /// is not answered. Only a closing may change what is shared, as the copy
    /// the window showed goes with it.
    pub(crate) fn heard_hold(&self, view: View, message: &Value) -> bool {
        // The app itself, which no mod can pass for: its names are not empty.
        if view.1.is_empty() && message.get("closed").is_some() {
            let mut state = lock(&self.state);
            state
                .autos
                .holds
                .retain(|(_, (origin, _))| *origin != view.0);
            state.history.closed(view.0);
            if state.copies.closed(view.0.window()) {
                state.dirty = true;
            }
            return true;
        }
        let Some(held) = message.get("auto_hold").and_then(Value::as_bool) else {
            return false;
        };
        let id = message.get("chat").and_then(Value::as_str);
        let mut state = lock(&self.state);
        let State { autos, chats, .. } = &mut *state;
        autos
            .holds
            .retain(|(id, _)| chats.iter().any(|chat| chat.id == *id));
        if let Some(id) = id
            && self.starters.allows(&view.1)
            && chats
                .iter()
                .any(|chat| chat.id == id && chat.owner == crate::owner(&view.1))
        {
            autos.hold(id, view, held);
        }
        true
    }

    /// `{ auto = bool, chat, held? }`.
    pub(crate) fn set_auto(
        &self,
        view: View,
        id: &str,
        message: &Value,
    ) -> Result<Option<Value>, String> {
        let flag = |key: &str| message.get(key).and_then(Value::as_bool);
        let owner = crate::owner(&view.1);
        let mut state = lock(&self.state);
        if flag("auto") == Some(true) {
            state.require_moltis_if_local(id)?;
        }
        let state = &mut *state;
        let chat = state
            .chats
            .iter()
            .find(|chat| chat.id == id && chat.owner == owner)
            .ok_or("no such chat")?;
        if flag("auto") != Some(true) {
            state.autos.on.remove(id);
        } else if matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_)) {
            return Err("the chat is not running".to_owned());
        } else {
            let mut auto = Auto::new(chat.transcript.as_ref());
            // Turned on in a second view too: what is on its way goes once.
            auto.sent = (state.autos.on.remove(id))
                .and_then(|old| old.sent)
                .filter(|(_, _, at)| at.elapsed() < START);
            state.autos.on.insert(id.to_owned(), auto);
            if let Some(held) = flag("held") {
                state.autos.hold(id, view, held);
            }
        }
        Ok(Some(json!({ "chat": id })))
    }

    /// Looks at each chat Auto is on in, and sends what is next there.
    pub(crate) fn drive_autos(&self) {
        let now = Instant::now();
        let mut state = lock(&self.state);
        if state.autos.on.is_empty() {
            return;
        }
        let suggests = state.suggests;
        let State {
            autos,
            chats,
            dirty,
            sharing,
            versions,
            ..
        } = &mut *state;
        autos.on.retain(|id, _| {
            let running = chats.iter().any(|chat| {
                chat.id == *id && !matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_))
            });
            *dirty |= !running;
            running
        });
        for chat in chats.iter_mut().filter(|chat| chat.phase == Phase::Live) {
            // The next turn changes the files this one is kept by, and what
            // the user sent goes first.
            if versions.waits(chat)
                || chat.restarts()
                || chat.waiting() > 0
                || sharing.is_forwarded(&chat.id)
            {
                continue;
            }
            let held = autos.holds(&chat.id);
            let (Some(auto), Some(transcript)) = (autos.on.get_mut(&chat.id), &chat.transcript)
            else {
                continue;
            };
            let (stage, send) = auto.look(transcript, held, now);
            if let Some((entry, step)) = send
                && let Some(writer) = chat.writer.as_mut()
            {
                let text = tell(Sender::Auto, &step);
                // One that drops shows as unsent, never goes twice.
                crate::link::command(
                    writer,
                    herdr_chat_protocol::CommandId::random(),
                    crate::commands::typed(text, Vec::new()),
                    suggests,
                );
                auto.sent = Some((Sender::Auto, entry, now));
                if let Stage::Working { count, .. } = &stage {
                    auto.count = *count;
                }
            }
            if auto.stage != stage {
                auto.stage = stage;
                *dirty = true;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
pub(crate) mod tests;
