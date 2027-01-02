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
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{Receiver, RecvTimeoutError, Sender, channel},
        },
        thread,
        time::Duration,
    },
};

/// Telegram shows "typing…" for five seconds.
const TYPES: Duration = Duration::from_secs(4);
const TRIES: u32 = 4;
/// How soon a wait ends once it is cut.
const NAP: Duration = Duration::from_secs(1);

enum Say {
    Text(SecretString, i64, String),
    Typing(SecretString, i64, bool),
}

/// Dropped, it ends: what is still to be said is not. Also one of a provider
/// that starts again, as nothing could stop it any more.
pub(super) struct Voice {
    says: Sender<Say>,
    cut: Arc<AtomicBool>,
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.cut.store(true, Ordering::Release);
    }
}

impl Voice {
    pub(super) fn start(call: Call) -> Option<Self> {
        let (says, said) = channel();
        let cut = Arc::new(AtomicBool::new(false));
        let ends = Arc::clone(&cut);
        thread::Builder::new()
            .name("telegram-speak".to_owned())
            .spawn(move || run(&call, &said, &ends))
            .inspect_err(|error| tracing::warn!("telegram: cannot write: {error}"))
            .ok()?;
        Some(Self { says, cut })
    }

    pub(super) fn say(&self, token: &SecretString, to: i64, text: &str) {
        let _ = self
            .says
            .send(Say::Text(token.clone(), to, text.to_owned()));
    }

    pub(super) fn typing(&self, token: &SecretString, to: i64, on: bool) {
        let _ = self.says.send(Say::Typing(token.clone(), to, on));
    }
}

fn run(call: &Call, said: &Receiver<Say>, cut: &AtomicBool) {
    let mut typing: Option<(SecretString, i64)> = None;
    loop {
        let say = if typing.is_some() {
            said.recv_timeout(TYPES)
        } else {
            said.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        if cut.load(Ordering::Acquire) {
            return;
        }
        match say {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {},
            Ok(Say::Typing(token, to, on)) => typing = on.then_some((token, to)),
            Ok(Say::Text(token, to, text)) => {
                for piece in format::pieces(&text) {
                    write(call, &token, to, &piece, &|wait| sleep(wait, cut));
                }
                if cut.load(Ordering::Acquire) {
                    return;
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

/// Waits, perhaps not at all, and says whether to go on.
fn sleep(wait: Duration, cut: &AtomicBool) -> bool {
    let mut left = wait;
    while !left.is_zero() && !cut.load(Ordering::Acquire) {
        let nap = left.min(NAP);
        thread::sleep(nap);
        left -= nap;
    }
    !cut.load(Ordering::Acquire)
}

fn write(
    call: &Call,
    token: &SecretString,
    to: i64,
    piece: &format::Piece,
    sleep: &dyn Fn(Duration) -> bool,
) {
    let send = |args: &Value| {
        // Cut since the last request, as between the pieces of a long answer.
        if !sleep(Duration::ZERO) {
            return Ok(());
        }
        for attempt in 1..=TRIES {
            let wait = match call(token, "sendMessage", args) {
                Err(Fault::Unreachable) if attempt < TRIES => Duration::from_secs(1 << attempt),
                // All of it: asking sooner is refused again.
                Err(Fault::Later(wait)) if attempt < TRIES => wait,
                done => return done.map(drop),
            };
            if !sleep(wait) {
                return Ok(());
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::{collections::VecDeque, sync::Mutex},
    };

    #[test]
    fn a_message_waits_as_long_as_telegram_asks() {
        let answers = Mutex::new(VecDeque::from([
            Err(Fault::Later(Duration::from_secs(120))),
            Err(Fault::Unreachable),
            Ok(Value::Null),
        ]));
        let call: Call = Arc::new(move |_, _, _| answers.lock().unwrap().pop_front().unwrap());
        let waits = Mutex::new(Vec::new());
        let token = SecretString::from("1:a".to_owned());
        for piece in format::pieces("Hello") {
            write(&call, &token, 1, &piece, &|wait| {
                if !wait.is_zero() {
                    waits.lock().unwrap().push(wait.as_secs());
                }
                true
            });
        }
        assert_eq!(*waits.lock().unwrap(), [120, 4]);
    }

    /// What is sent of a long answer, where the first request is under way
    /// as the voice is cut, and ends as `first`.
    fn sent_once_cut(first: Result<Value, Fault>) -> usize {
        let cut = Arc::new(AtomicBool::new(false));
        let sent = Arc::new(Mutex::new(0));
        let first = Mutex::new(Some(first));
        let (cuts, counts) = (Arc::clone(&cut), Arc::clone(&sent));
        let call: Call = Arc::new(move |_, _, _| {
            *counts.lock().unwrap() += 1;
            cuts.store(true, Ordering::Release);
            first.lock().unwrap().take().unwrap_or(Ok(Value::Null))
        });
        let (says, said) = channel();
        let token = SecretString::from("1:a".to_owned());
        let text = "A long line.\n".repeat(2000);
        assert!(format::pieces(&text).len() > 1);
        says.send(Say::Text(token, 1, text)).unwrap();
        run(&call, &said, &cut);
        *sent.lock().unwrap()
    }

    #[test]
    fn a_voice_that_is_cut_sends_no_more_of_a_long_answer() {
        assert_eq!(sent_once_cut(Ok(Value::Null)), 1);
        // Nor is what was refused tried again as plain text.
        assert_eq!(sent_once_cut(Err(Fault::Bad(String::new()))), 1);
    }

    #[test]
    fn a_voice_that_is_dropped_says_no_more() {
        let (began, begins) = channel();
        let (goes, go) = channel::<()>();
        let go = Mutex::new(go);
        let call: Call = Arc::new(move |_, _, _| {
            began.send(()).unwrap();
            // Until the voice is gone, or for good if it says more.
            let _ = go.lock().unwrap().recv();
            Ok(Value::Null)
        });
        let voice = Voice::start(call).unwrap();
        let token = SecretString::from("1:a".to_owned());
        voice.say(&token, 1, &"A long line.\n".repeat(2000));
        voice.say(&token, 1, "Another.");
        begins.recv().unwrap();
        drop(voice);
        drop(goes);
        // The thread ends, and with it the call that tells of each request.
        assert!(begins.recv().is_err());
    }

    #[test]
    fn a_voice_that_is_cut_waits_no_longer() {
        let cut = AtomicBool::new(true);
        assert!(!sleep(Duration::from_secs(600), &cut));
        assert!(sleep(Duration::ZERO, &AtomicBool::new(false)));
    }
}
