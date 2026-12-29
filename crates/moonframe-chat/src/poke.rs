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
    crate::{Chat, Chats, Phase, commands::typed, lock, recording, send_command, wake::ASLEEP},
    herdr_chat_protocol::{Command, EntryKind, Transcript},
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

/// Pokes sent to each chat in a row as of the last one: a long chat loses its
/// oldest entries, and must not lose the count with them.
pub(crate) type Pokes = HashMap<String, usize>;

/// How many pokes `chat` got since the user last wrote, `kept` being what was
/// counted before.
fn in_a_row(chat: Option<&Transcript>, kept: usize) -> usize {
    let mut count = 0;
    for entry in chat.into_iter().flat_map(|chat| chat.entries.iter().rev()) {
        let EntryKind::User { text, guest, .. } = &entry.kind else {
            continue;
        };
        if poked(text).0.is_some() {
            count += 1;
        } else if guest.is_none() && told(text).0 != Some(Sender::Auto) {
            return count;
        }
    }
    count.max(kept)
}

/// Whether one waits for the turn before it.
fn waits(chat: &Chat) -> bool {
    let is_poke = |text: &str| poked(text).0.is_some();
    let held = chat.held.iter().any(|(_, command)| match command {
        Command::Prompt { text, .. } => is_poke(text),
        _ => false,
    });
    let mut queued = chat.transcript.iter().flat_map(|chat| &chat.queued);
    held || queued.any(|queued| is_poke(&queued.text))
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
        let (asleep, count) = {
            let state = lock(&self.state);
            let chat = (state.chat(id))
                .filter(|chat| chat.owner == owner && chat.agent != recording::AGENT)
                .ok_or("no such chat")?;
            if chat.fresh {
                return Err("the user has not written in that chat yet".to_owned());
            }
            if waits(chat) {
                return Err("a poke waits in that chat already".to_owned());
            }
            let kept = state.pokes.get(id).copied().unwrap_or(0);
            let count = in_a_row(chat.transcript.as_ref(), kept);
            if count >= MOST {
                return Err(format!(
                    "that chat was poked {count} times since the user last wrote in it: it \
                     takes no more until they do"
                ));
            }
            let asleep = match &chat.phase {
                Phase::Ended(why) if why == ASLEEP => true,
                Phase::Ended(_) | Phase::Failed(_) => {
                    return Err("that chat has ended: the user can resume it".to_owned());
                },
                _ => false,
            };
            (asleep, count)
        };
        if asleep {
            self.resume(host, owner, id)?;
        }
        let mut state = lock(&self.state);
        let command = typed(poke(by, words), Vec::new());
        // The program's own answer comes under another name: this one is given
        // now, as an agent waits for it.
        send_command(&mut state, from, id, command, (json!("poked"), "poked"))?;
        state.pokes.insert(id.to_owned(), count + 1);
        Ok(Some(json!({ "chat": id })))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::tests::{chats, message, replies},
        herdr_chat_protocol::{Entry, EntryId},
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
        assert_eq!(in_a_row(Some(&said(&two)), 0), 2);
        assert_eq!(in_a_row(Some(&said(&[one.clone(), go])), 5), 0);
        // Where the row began may be gone from a long chat.
        assert_eq!(in_a_row(Some(&said(&[one])), 4), 4);
        assert_eq!(in_a_row(None, 3), 3);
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
        let answer = |chats: &mut Chats, from: &str, ask: &str| {
            chats.receive(&host, from, message(ask));
            replies(&seen).pop().unwrap()
        };
        // It waits for a chat that starts, and is told from the user's words.
        assert_eq!(answer(&mut chats, "shell", ask)["ok"], true);
        {
            let state = lock(&chats.state);
            let (_, Command::Prompt { text, .. }) = &state.chat("a").unwrap().held[0] else {
                panic!("no prompt is held");
            };
            assert_eq!(poked(text), (Some("forum"), "Done?"));
        }
        let twice = answer(&mut chats, "shell", ask);
        assert!(twice["error"].as_str().unwrap().contains("waits"));
        for _ in 1..MOST {
            lock(&chats.state).chat_mut("a").unwrap().held.clear();
            assert_eq!(answer(&mut chats, "shell", ask)["ok"], true);
        }
        lock(&chats.state).chat_mut("a").unwrap().held.clear();
        let more = answer(&mut chats, "shell", ask);
        assert!(more["error"].as_str().unwrap().contains("5 times"));

        // Only the shell passes one on, and never to a chat the user ended.
        assert_eq!(answer(&mut chats, "window-1", ask)["ok"], false);
        {
            let mut state = lock(&chats.state);
            state.pokes.clear();
            state.chat_mut("a").unwrap().phase = Phase::Ended("closed".to_owned());
        }
        let ended = answer(&mut chats, "shell", ask);
        assert!(ended["error"].as_str().unwrap().contains("has ended"));
        let none = ask.replace("\"a\"", "\"b\"");
        assert_eq!(answer(&mut chats, "shell", &none)["error"], "no such chat");
    }
}
