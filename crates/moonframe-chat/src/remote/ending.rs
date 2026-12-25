//! Chats the user closed whose program, on another computer, is still to be
//! ended. They stay in the records until it is, as that computer may be off.

use {
    super::{
        scripts::{self, Place},
        shell::Fault,
    },
    crate::{Chat, Shared, State, lock},
    serde_json::{Value, json},
    std::{sync::Arc, thread, time::Duration},
};

/// How long after a computer was away it is tried again, and at most.
const FIRST: Duration = Duration::from_secs(5);
const LONGEST: Duration = Duration::from_secs(10 * 60);
/// The most that wait; the oldest go first.
const MOST: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Leaving {
    host: String,
    cwd: String,
}

impl Leaving {
    pub(crate) fn record(&self) -> Value {
        json!({ "host": self.host, "cwd": self.cwd })
    }

    pub(crate) fn restore(record: &Value) -> Option<Self> {
        let text = |key: &str| Some(record.get(key)?.as_str()?.to_owned());
        Some(Self {
            host: text("host")?,
            cwd: text("cwd")?,
        })
    }
}

impl State {
    /// `chat`, no longer among the chats, is to be ended on its computer.
    pub(crate) fn leave(&mut self, chat: &Chat) {
        if let Some(host) = &chat.host {
            self.leave_place(host.id.clone(), chat.cwd.clone());
        }
    }

    /// The chat in the folder `cwd` of the computer `host` is to be ended.
    pub(super) fn leave_place(&mut self, host: String, cwd: String) {
        self.remote.leaving.push(Leaving { host, cwd });
        let over = self.remote.leaving.len().saturating_sub(MOST);
        self.remote.leaving.drain(..over);
        self.unsaved = true;
        self.remote.bell.ring();
    }
}

/// Ends what is to be ended, on a thread, which goes on until all is.
pub(crate) fn go_on(shared: &Shared) {
    {
        let mut state = lock(shared);
        if state.remote.leaving.is_empty() || state.remote.ending {
            return;
        }
        state.remote.ending = true;
    }
    let worker = Arc::clone(shared);
    let spawned = thread::Builder::new()
        .name("chat-ending".to_owned())
        .spawn(move || run(&worker));
    if spawned.is_err() {
        lock(shared).remote.ending = false;
    }
}

fn run(shared: &Shared) {
    let mut pause = FIRST;
    loop {
        let (leaving, hosts, bell, rung) = {
            let mut state = lock(shared);
            if state.detached || state.remote.leaving.is_empty() {
                state.remote.ending = false;
                return;
            }
            let bell = Arc::clone(&state.remote.bell);
            let rung = bell.count();
            (
                state.remote.leaving.clone(),
                state.remote.hosts.clone(),
                bell,
                rung,
            )
        };
        let mut away: Vec<&str> = Vec::new();
        // One that refuses may ask for a key each time: only as the user does
        // something with a chat, or at the next launch.
        let mut most = None;
        for left in &leaving {
            if away.contains(&left.host.as_str()) {
                continue;
            }
            let ended = match Place::of(&left.cwd) {
                Some(place) => hosts.machine(&left.host).and_then(|machine| {
                    machine.try_anew();
                    machine.run(&scripts::end(&place), 1024)
                }),
                None => Err(Fault::Unknown),
            };
            match ended {
                Err(fault @ (Fault::Away | Fault::Refused)) => {
                    if fault == Fault::Away {
                        most = Some(pause);
                    }
                    away.push(&left.host);
                    continue;
                },
                Err(fault) => tracing::warn!("chat: a closed chat is not ended: {fault}"),
                Ok(_) => {},
            }
            let mut state = lock(shared);
            state.remote.leaving.retain(|leaving| leaving != left);
            state.unsaved = true;
        }
        if away.is_empty() {
            pause = FIRST;
            continue;
        }
        bell.wait(rung, most);
        pause = (pause * 2).min(LONGEST);
    }
}
