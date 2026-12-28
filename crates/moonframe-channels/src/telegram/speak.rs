//! A thread that writes to Telegram, one message after the other, and shows
//! "typing…" while the agent works.

use {
    super::{
        api::{Call, Fault},
        format,
    },
    secrecy::SecretString,
    serde_json::{Value, json},
    std::{
        sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
        thread,
        time::Duration,
    },
};

/// Telegram shows "typing…" for five seconds.
const TYPES: Duration = Duration::from_secs(4);
const TRIES: u32 = 4;
const LONGEST: Duration = Duration::from_secs(30);

enum Say {
    /// Nothing more to the one it was typing to.
    Hush,
    Text(SecretString, i64, String),
    Typing(SecretString, i64, bool),
}

pub(super) struct Voice(Sender<Say>);

impl Voice {
    /// It ends once dropped and all is said.
    pub(super) fn start(call: Call) -> Option<Self> {
        let (sender, said) = channel();
        thread::Builder::new()
            .name("telegram-speak".to_owned())
            .spawn(move || run(&call, &said))
            .inspect_err(|error| tracing::warn!("telegram: cannot write: {error}"))
            .ok()?;
        Some(Self(sender))
    }

    pub(super) fn say(&self, token: &SecretString, to: i64, text: &str) {
        let _ = self.0.send(Say::Text(token.clone(), to, text.to_owned()));
    }

    pub(super) fn typing(&self, token: &SecretString, to: i64, on: bool) {
        let _ = self.0.send(Say::Typing(token.clone(), to, on));
    }

    pub(super) fn hush(&self) {
        let _ = self.0.send(Say::Hush);
    }
}

fn run(call: &Call, said: &Receiver<Say>) {
    let mut typing: Option<(SecretString, i64)> = None;
    loop {
        let say = if typing.is_some() {
            said.recv_timeout(TYPES)
        } else {
            said.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match say {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {},
            Ok(Say::Hush) => typing = None,
            Ok(Say::Typing(token, to, on)) => typing = on.then_some((token, to)),
            Ok(Say::Text(token, to, text)) => {
                for piece in format::pieces(&text) {
                    write(call, &token, to, &piece);
                }
            },
        }
        if let Some((token, to)) = &typing {
            // One missed is no loss: the next is soon.
            let _ = call(
                token,
                "sendChatAction",
                &json!({ "chat_id": to, "action": "typing" }),
            );
        }
    }
}

fn write(call: &Call, token: &SecretString, to: i64, piece: &format::Piece) {
    let send = |args: &Value| {
        for attempt in 1..=TRIES {
            match call(token, "sendMessage", args) {
                Err(Fault::Unreachable) if attempt < TRIES => {
                    thread::sleep(Duration::from_secs(1 << attempt));
                },
                Err(Fault::Later(wait)) if attempt < TRIES => thread::sleep(wait.min(LONGEST)),
                done => return done.map(drop),
            }
        }
        Ok(())
    };
    // A preview would have Telegram open an address the agent wrote.
    let plain = json!({
        "chat_id": to, "text": piece.plain, "link_preview_options": { "is_disabled": true },
    });
    let mut formatted = plain.clone();
    formatted["text"] = json!(piece.html);
    formatted["parse_mode"] = json!("HTML");
    let mut done = send(&formatted);
    if matches!(done, Err(Fault::Bad(_))) {
        done = send(&plain);
    }
    if let Err(fault) = done {
        tracing::warn!("telegram: a message was not sent: {fault:?}");
    }
}
