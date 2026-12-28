//! Chats the user talks with from a messaging service (moonframe-channels):
//! `[settings] channels = "user:mods/window-*"` turns that on, and says where
//! a new one works, as a `start`'s `cwd` does.
//!
//! What the user wrote there comes from the service's own provider, in this
//! process, and never through a mod. It goes on in the chat the service names,
//! or starts one, as the shell's own. They get the answer, but answer nothing
//! an agent asks from there: that waits for them in the app. So nothing is
//! sent to a chat in a mode that never asks, and what they write is never a
//! `!` command (`bang`) or one of the agent's `/` commands.
//!
//! Such a chat starts without the app's brief, which only a view has: it is
//! shared as `unbriefed` until a view sends it a prompt, with that brief as
//! its `context`.

use {
    crate::{Chat, Chats, Phase, State, bang, lock, now_ms, offers, send_command},
    herdr_chat_protocol::{
        Command, Device, EntryId, EntryKind, Origin, PermissionId, Status, Transcript, TurnEnd, Via,
    },
    moonframe_channels::{Ask, Hub, Serving, Told, shared},
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        sync::{Mutex, PoisonError},
        time::{Duration, Instant},
    },
};

/// The mod whose chats these are.
const OWNER: &str = "shell";
/// What a channel sends as: the shell's own, though no component's name has a
/// colon.
const FROM: &str = "shell/channel:";
/// How long a question is there before the user is told: the app answers some
/// itself.
const SETTLES: Duration = Duration::from_millis(1500);
/// How long a sent prompt may take to show in a chat that does nothing.
const SHOWS: Duration = Duration::from_secs(60);
/// The longest title of what is asked.
const MAX_WHAT: usize = 300;
/// Prompts of one channel that wait for its chat.
const MAX_WAITING: usize = 8;

/// What the agent is told with each prompt from there.
const NOTE: &str = "The user is away from this computer and wrote this in a messaging app on their phone, where they read your answer. \
Answer in a few short plain sentences: no tables, no headings, no pictures. They see only your answer, not your window, your steps or your files, \
so don't change the window unless they ask for that. What you need permission for waits until they are back at this computer: \
prefer what needs none, and say so when something has to wait.";

/// Prompts the chat's program did not take, by channel, and why.
static REFUSED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

pub(crate) fn is_from(from: &str) -> bool {
    from.starts_with(FROM)
}

/// Whether the answer to a command is a channel's, which no mod gets.
pub(crate) fn answered(to: &str, answer: &Value) -> bool {
    let Some(channel) = to.strip_prefix(FROM) else {
        return false;
    };
    if answer["ok"] == false {
        let why = answer["error"]
            .as_str()
            .unwrap_or("The chat did not take it.");
        REFUSED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((channel.to_owned(), why.to_owned()));
    }
    true
}

/// A prompt in the chat, and the last entry there was before it.
struct Sent {
    text: String,
    after: Option<EntryId>,
    at: Instant,
}

/// What a channel waits for in one chat.
struct Talk {
    channel: String,
    chat: String,
    /// Prompts for a chat not ready yet.
    waits: Vec<String>,
    sent: Vec<Sent>,
    /// What the agent asks, since when, and whether the user was told.
    asked: Vec<(PermissionId, Instant, bool)>,
}

impl Talk {
    fn more(&self) -> bool {
        !self.waits.is_empty() || !self.sent.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct Channels {
    /// Where a new chat works; none, and nothing is taken.
    cwd: Option<String>,
    hub: Hub,
    talks: Vec<Talk>,
    _serving: Option<Serving>,
}

impl Channels {
    pub(crate) fn from_settings(settings: &Value, host: &Handle) -> Self {
        Self::at(settings, host, shared().clone())
    }

    fn at(settings: &Value, host: &Handle, hub: Hub) -> Self {
        let Some(cwd) = settings.get("channels").and_then(Value::as_str) else {
            return Self::default();
        };
        let host = host.clone();
        Self {
            cwd: Some(cwd.to_owned()),
            _serving: Some(hub.serve(move || host.wake())),
            hub,
            talks: Vec::new(),
        }
    }
}

/// What a look at a talk found.
enum Found {
    Answer(String),
    Problem(String),
}

impl Chats {
    pub(crate) fn tick_channels(&mut self, host: &Handle) {
        if self.channels.cwd.is_none() {
            return;
        }
        let refused = std::mem::take(&mut *REFUSED.lock().unwrap_or_else(PoisonError::into_inner));
        for (channel, why) in refused {
            if let Some(talk) = self
                .channels
                .talks
                .iter_mut()
                .find(|t| t.channel == channel)
            {
                talk.sent.pop();
                let more = talk.more();
                self.channels
                    .hub
                    .tell(&channel, Told::Problem { why, more });
            }
        }
        for (channel, ask) in self.channels.hub.take() {
            let done = match ask {
                Ask::Leave => {
                    self.channels.talks.retain(|talk| talk.channel != channel);
                    Ok(())
                },
                Ask::Prompt { chat, text } => self.channel_prompt(host, &channel, chat, text),
                Ask::Stop { chat } => self.channel_stop(&channel, &chat),
            };
            if let Err(why) = done {
                let more = self
                    .channels
                    .talks
                    .iter()
                    .any(|t| t.channel == channel && t.more());
                self.channels
                    .hub
                    .tell(&channel, Told::Problem { why, more });
            }
        }
        let mut talks = std::mem::take(&mut self.channels.talks);
        for talk in &mut talks {
            self.follow(talk, Instant::now());
        }
        talks.retain(Talk::more);
        self.channels.talks = talks;
    }

    fn channel_prompt(
        &mut self,
        host: &Handle,
        channel: &str,
        chat: Option<String>,
        text: String,
    ) -> Result<(), String> {
        if bang::is_slash_command(&text) {
            return Err("The agent's own commands work only in the app.".to_owned());
        }
        let ended = {
            let state = lock(&self.state);
            let known = chat.as_deref().and_then(|id| state.chat(id));
            known
                .filter(|chat| chat.owner == OWNER && !chat.closing)
                .map(|chat| matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_)))
        };
        // One deleted since is not there: the next is new.
        let id = match (chat, ended) {
            (Some(id), Some(ended)) => {
                if ended {
                    self.resume(host, OWNER, &id)?;
                }
                id
            },
            _ => self.channel_start(host, channel)?,
        };
        let talks = &mut self.channels.talks;
        if let Some(talk) = talks
            .iter_mut()
            .find(|t| t.channel == channel && t.chat == id)
        {
            if talk.waits.len() >= MAX_WAITING {
                return Err("Too much waits already. Try again after the next answer.".to_owned());
            }
            talk.waits.push(text);
            return Ok(());
        }
        talks.push(Talk {
            channel: channel.to_owned(),
            chat: id,
            waits: vec![text],
            sent: Vec::new(),
            asked: Vec::new(),
        });
        Ok(())
    }

    /// A new chat of the shell's, in a mode in which its agent asks.
    fn channel_start(&mut self, host: &Handle, channel: &str) -> Result<String, String> {
        let cwd = self.channels.cwd.clone().unwrap_or_default();
        let mut start = json!({ "start": "", "cwd": cwd });
        let agent = self.ask(&start, "start")?.agent;
        if let Some(mode) = offers::asking_mode(&agent, &lock(&self.state).offers) {
            start["mode"] = json!(mode);
        }
        start["start"] = json!(agent);
        let started = self.start_chat(host, OWNER, &start)?;
        let id = started["chat"].as_str().unwrap_or_default().to_owned();
        {
            let mut state = lock(&self.state);
            if let Some(chat) = state.chat_mut(&id) {
                chat.unbriefed = true;
            }
            state.unsaved = true;
            state.dirty = true;
        }
        let chat = id.clone();
        self.channels.hub.tell(channel, Told::Started { chat });
        Ok(id)
    }

    fn channel_stop(&mut self, channel: &str, id: &str) -> Result<(), String> {
        let talks = &mut self.channels.talks;
        let waited = talks
            .iter_mut()
            .find(|t| t.channel == channel && t.chat == id);
        let mut dropped = false;
        if let Some(talk) = waited {
            dropped = !talk.waits.is_empty();
            talk.waits.clear();
            if dropped && talk.sent.is_empty() {
                return Err("Stopped.".to_owned());
            }
        }
        let mut state = lock(&self.state);
        let works = state.chat(id).is_some_and(|chat| {
            let transcript = chat.transcript.as_ref();
            chat.owner == OWNER && transcript.is_some_and(|t| t.status == Status::Working)
        });
        if !works {
            return Err(if dropped {
                "Stopped."
            } else {
                "Nothing is running."
            }
            .to_owned());
        }
        let from = format!("{FROM}{channel}");
        send_command(
            &mut state,
            &from,
            id,
            Command::Cancel,
            (json!("channel"), "cancel"),
        )
        .map(drop)
    }

    /// Sends what waits once the chat takes it, and tells what came of the rest.
    fn follow(&self, talk: &mut Talk, now: Instant) {
        let tell = |told| self.channels.hub.tell(&talk.channel, told);
        let over = {
            let state = lock(&self.state);
            match state.chat(&talk.chat) {
                None => Some("The chat was deleted. Write again to start another.".to_owned()),
                Some(chat) => match &chat.phase {
                    Phase::Failed(why) => Some(format!("The chat did not start: {why}")),
                    Phase::Ended(why) if !chat.restarts() => Some(format!("The chat ended: {why}")),
                    _ => None,
                },
            }
        };
        if let Some(why) = over {
            talk.waits.clear();
            talk.sent.clear();
            tell(Told::Problem { why, more: false });
            return;
        }
        let waiting = std::mem::take(&mut talk.waits);
        let ready = match (waiting.is_empty(), self.takes(&talk.chat)) {
            (true, _) => Ok(false),
            (false, takes) => takes,
        };
        let mut problem = None;
        match ready {
            Ok(false) => talk.waits = waiting,
            Err(why) => problem = Some(why),
            Ok(true) => {
                for text in waiting {
                    match self.channel_send(&talk.channel, &talk.chat, &text) {
                        Ok(sent) => talk.sent.push(sent),
                        Err(why) => problem = Some(why),
                    }
                }
            },
        }
        if let Some(why) = problem {
            let more = talk.more();
            tell(Told::Problem { why, more });
        }
        let mut state = lock(&self.state);
        let Some(chat) = state.chat_mut(&talk.chat) else {
            return;
        };
        let Some(transcript) = &chat.transcript else {
            return;
        };
        let found = ended(transcript, &mut talk.sent, now);
        let asks = (chat.phase == Phase::Live && !talk.sent.is_empty())
            .then(|| asks(transcript, &mut talk.asked, now))
            .flatten();
        drop(state);
        if let Some(found) = found {
            let more = talk.more();
            tell(match found {
                Found::Answer(text) => Told::Answer { text, more },
                Found::Problem(why) => Told::Problem { why, more },
            });
        }
        if let Some(asks) = asks {
            tell(asks);
        }
    }

    /// Whether chat `id` takes a prompt now; an error says why it never will
    /// as it is.
    fn takes(&self, id: &str) -> Result<bool, String> {
        let state = lock(&self.state);
        state.chat(id).map_or(Ok(false), takes)
    }

    fn channel_send(&self, channel: &str, id: &str, text: &str) -> Result<Sent, String> {
        let context = self
            .with_words(id, Some(NOTE.to_owned()))
            .unwrap_or_default();
        let text = moonframe_chat_view::frame(&context, text);
        let mut state = lock(&self.state);
        // It may have changed since it was looked at.
        if let Some(chat) = state.chat(id) {
            takes(chat)?;
        }
        let after = last(&state, id);
        let command = Command::Prompt {
            text: text.clone(),
            attachments: Vec::new(),
            origin: Some(Origin::new(Device::Other, Via::Other)),
        };
        let from = format!("{FROM}{channel}");
        send_command(&mut state, &from, id, command, (json!(now_ms()), "prompt"))?;
        Ok(Sent {
            text,
            after,
            at: Instant::now(),
        })
    }
}

fn last(state: &State, id: &str) -> Option<EntryId> {
    let transcript = state.chat(id)?.transcript.as_ref()?;
    transcript.entries.last().map(|entry| entry.id)
}

fn takes(chat: &Chat) -> Result<bool, String> {
    if chat.phase != Phase::Live {
        return Ok(false);
    }
    let Some(transcript) = &chat.transcript else {
        return Ok(false);
    };
    if transcript.auth.is_some() {
        return Err("The agent needs you to sign in again. Do that in the app.".to_owned());
    }
    if let Status::Failed { message, .. } = &transcript.status {
        return Err(format!("The agent stopped: {message}"));
    }
    if matches!(transcript.status, Status::Starting) || transcript.session.is_none() {
        return Ok(false);
    }
    if transcript.auto_accept || moonframe_chat_view::never_asks(transcript) {
        return Err(
            "This chat acts without asking you, so it takes nothing from here. \
             Pick a mode that asks in the app, or send /new for another chat."
                .to_owned(),
        );
    }
    Ok(transcript.status.accepts_prompts())
}

/// How the turn of the first of `sent` ended, which takes it and those sent
/// into the same turn off the list.
fn ended(transcript: &Transcript, sent: &mut Vec<Sent>, now: Instant) -> Option<Found> {
    let entries = &transcript.entries;
    // Auto puts words of its own before a prompt.
    let place = |sent: &Sent| {
        entries.iter().position(|entry| {
            sent.after.is_none_or(|after| entry.id > after)
                && matches!(&entry.kind, EntryKind::User { text, .. } if text.ends_with(&sent.text))
        })
    };
    let first = sent.first()?;
    let still = transcript.status != Status::Working;
    let Some(begins) = place(first) else {
        if !still || !transcript.queued.is_empty() || now.duration_since(first.at) < SHOWS {
            return None;
        }
        sent.remove(0);
        return Some(Found::Problem(
            "The chat did not take it. Send it again.".to_owned(),
        ));
    };
    let turn = entries
        .iter()
        .enumerate()
        .skip(begins)
        .find_map(|(at, entry)| match &entry.kind {
            EntryKind::Turn(turn) => Some((at, turn.end)),
            _ => None,
        });
    let (ends, end) = turn?;
    let answer: Vec<String> = entries
        .iter()
        .take(ends)
        .skip(begins)
        .filter_map(|entry| match &entry.kind {
            EntryKind::Agent { text } => Some(
                moonframe_chat_view::without_suggestions(text, false)
                    .trim()
                    .to_owned(),
            ),
            _ => None,
        })
        .filter(|text| !text.is_empty())
        .collect();
    let answer = answer.join("\n\n");
    sent.retain(|sent| place(sent).is_none_or(|at| at > ends));
    let why = match end {
        TurnEnd::Cancelled => Some("Stopped."),
        TurnEnd::Failed | TurnEnd::Refused => Some("The agent could not finish this."),
        TurnEnd::Limit => Some("The agent reached its limit before it was done."),
        TurnEnd::Done | TurnEnd::Other => None,
    };
    Some(match (why, answer.is_empty()) {
        (None, true) => Found::Answer("Done.".to_owned()),
        (None, false) => Found::Answer(answer),
        (Some(why), true) => Found::Problem(why.to_owned()),
        (Some(why), false) => Found::Answer(format!("{answer}\n\n{why}")),
    })
}

/// What the agent asks that the user was not told of, or that nothing is asked
/// any more.
fn asks(
    transcript: &Transcript,
    asked: &mut Vec<(PermissionId, Instant, bool)>,
    now: Instant,
) -> Option<Told> {
    let told = asked.iter().any(|(.., told)| *told);
    asked.retain(|(id, ..)| transcript.permissions.iter().any(|one| one.id == *id));
    if told && asked.is_empty() {
        return Some(Told::Working);
    }
    for one in &transcript.permissions {
        if !asked.iter().any(|(id, ..)| *id == one.id) {
            asked.push((one.id, now, false));
        }
    }
    let (id, _, told) = asked
        .iter_mut()
        .find(|(_, since, told)| !*told && now.duration_since(*since) >= SETTLES)?;
    *told = true;
    let one = transcript.permissions.iter().find(|one| one.id == *id)?;
    let question = one.question.as_ref();
    let what = question.map_or(&one.title, |question| &question.text);
    Some(Told::Asks {
        agent: transcript.agent.clone(),
        what: what.chars().take(MAX_WHAT).collect(),
        question: question.is_some(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests;
