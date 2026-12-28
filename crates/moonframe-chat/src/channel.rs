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
    crate::{Chat, Chats, Phase, State, bang, lock, offers, send_command},
    herdr_chat_protocol::{
        Command, Device, EntryId, EntryKind, Origin, PermissionId, Status, Transcript, TurnEnd, Via,
    },
    moonframe_channels::{Ask, Hub, Place, Serving, Told, shared},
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

/// A command the chat's program did not take.
struct Refused {
    channel: String,
    /// The number of its prompt, or none for a stop.
    prompt: Option<u64>,
    why: String,
}

static REFUSED: Mutex<Vec<Refused>> = Mutex::new(Vec::new());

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
            .push(Refused {
                channel: channel.to_owned(),
                prompt: answer["reply"].as_u64(),
                why: why.to_owned(),
            });
    }
    true
}

/// A prompt in the chat, and the last entry there was before it.
struct Sent {
    number: u64,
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
    /// The chat each channel's thread of now is in.
    threads: Vec<(String, u64, String)>,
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
            threads: Vec::new(),
        }
    }

    /// Whether an answer is still to come on `channel`, from any of its chats.
    fn more(&self, channel: &str) -> bool {
        self.talks.iter().any(|t| t.channel == channel && t.more())
    }

    /// The chat of `place`: messages sent before the channel knew of it have
    /// only its thread.
    fn chat_at(&self, channel: &str, place: Place) -> Option<String> {
        self.threads
            .iter()
            .find(|(name, thread, _)| name == channel && *thread == place.thread)
            .map(|(.., chat)| chat.clone())
            .or(place.chat)
    }

    fn refused(&mut self, refused: Refused) {
        let Refused {
            channel,
            prompt,
            why,
        } = refused;
        if let Some(number) = prompt {
            let talk = (self.talks.iter_mut())
                .find(|t| t.channel == channel && t.sent.iter().any(|s| s.number == number));
            // The user was told already of one that is not there.
            let Some(talk) = talk else {
                return;
            };
            talk.sent.retain(|sent| sent.number != number);
        }
        let more = self.more(&channel);
        self.hub.tell(&channel, Told::Problem { why, more });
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
        for one in refused {
            self.channels.refused(one);
        }
        for (channel, ask) in self.channels.hub.take() {
            let done = match ask {
                Ask::Leave => {
                    self.channels.talks.retain(|talk| talk.channel != channel);
                    self.channels.threads.retain(|(name, ..)| *name != channel);
                    Ok(())
                },
                Ask::Prompt { place, text } => self.channel_prompt(host, &channel, place, text),
                Ask::Stop { place } => self.channel_stop(&channel, place),
            };
            if let Err(why) = done {
                let more = self.channels.more(&channel);
                self.channels
                    .hub
                    .tell(&channel, Told::Problem { why, more });
            }
        }
        let mut talks = std::mem::take(&mut self.channels.talks);
        for at in 0..talks.len() {
            let others = talks.iter().enumerate().any(|(other, talk)| {
                other != at && talk.channel == talks[at].channel && talk.more()
            });
            self.follow(&mut talks[at], others, Instant::now());
        }
        talks.retain(Talk::more);
        self.channels.talks = talks;
    }

    fn channel_prompt(
        &mut self,
        host: &Handle,
        channel: &str,
        place: Place,
        text: String,
    ) -> Result<(), String> {
        if bang::is_slash_command(&text) {
            return Err("The agent's own commands work only in the app.".to_owned());
        }
        let thread = place.thread;
        let chat = self.channels.chat_at(channel, place);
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
            _ => self.channel_start(host, channel, thread)?,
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
    fn channel_start(
        &mut self,
        host: &Handle,
        channel: &str,
        thread: u64,
    ) -> Result<String, String> {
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
        let threads = &mut self.channels.threads;
        threads.retain(|(name, ..)| name != channel);
        threads.push((channel.to_owned(), thread, id.clone()));
        self.channels
            .hub
            .tell(channel, Told::Started { thread, chat });
        Ok(id)
    }

    fn channel_stop(&mut self, channel: &str, place: Place) -> Result<(), String> {
        let Some(id) = self.channels.chat_at(channel, place) else {
            return Err("Nothing is running.".to_owned());
        };
        let id = id.as_str();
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
    /// With `others`, another chat of the channel still has an answer to give.
    fn follow(&self, talk: &mut Talk, others: bool, now: Instant) {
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
            tell(Told::Problem { why, more: others });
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
            let more = others || talk.more();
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
            let more = others || talk.more();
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
        let number = self.channels.hub.fresh();
        send_command(&mut state, &from, id, command, (json!(number), "prompt"))?;
        Ok(Sent {
            number,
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
    // Each has an entry of its own, also where two say the same.
    let mut places: Vec<Option<usize>> = Vec::with_capacity(sent.len());
    for one in sent.iter() {
        // Auto puts words of its own before a prompt.
        let place = entries.iter().enumerate().position(|(at, entry)| {
            one.after.is_none_or(|after| entry.id > after)
                && !places.contains(&Some(at))
                && matches!(&entry.kind, EntryKind::User { text, .. } if text.ends_with(&one.text))
        });
        places.push(place);
    }
    let first = sent.first()?;
    let still = transcript.status != Status::Working;
    let Some(begins) = places[0] else {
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
    let mut places = places.into_iter();
    sent.retain(|_| places.next().flatten().is_none_or(|at| at > ends));
    for one in sent.iter_mut() {
        // The entries up to here were answered, and its turn is next.
        one.after = one.after.max(Some(entries[ends].id));
        one.at = now;
    }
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
