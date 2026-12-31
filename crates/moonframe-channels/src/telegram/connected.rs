//! The bot as one of the app's connections: what its Settings list, and what
//! the user does there.

use {
    super::{CHANNEL, Event, Telegram, now},
    moonframe_connections::{Act, Added, Connection, Fact, Service, State, shared},
    moonframe_providers::Handle,
    std::{
        sync::{
            Mutex,
            mpsc::{Sender, channel},
        },
        time::Duration,
    },
};

/// How long Settings waits for the provider's thread.
const LISTS: Duration = Duration::from_secs(5);
/// And to do what the user asked: the Keychain may ask them first.
const ACTS: Duration = Duration::from_secs(300);

struct Settings {
    events: Mutex<Sender<Event>>,
    host: Handle,
}

pub(super) fn add(events: Sender<Event>, host: Handle) -> Added {
    shared().add(CHANNEL, Settings {
        events: Mutex::new(events),
        host,
    })
}

impl Settings {
    fn ask<T>(
        &self,
        wait: Duration,
        event: impl FnOnce(Sender<Result<T, String>>) -> Event,
    ) -> Result<T, String> {
        let (reply, told) = channel();
        let events = self.events.lock().map_err(|_| "it stopped")?.clone();
        events.send(event(reply)).map_err(|_| "it stopped")?;
        self.host.wake();
        told.recv_timeout(wait)
            .map_err(|_| "Telegram does not answer.".to_owned())?
    }
}

impl Service for Settings {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        self.ask(LISTS, Event::Listed)
    }

    fn act(&self, _id: &str, act: Act) -> Result<(), String> {
        self.ask(ACTS, |reply| Event::Act { act, reply })
    }
}

impl Telegram {
    /// The bot, once someone may write to it.
    pub(super) fn connected(&self) -> Result<Vec<Connection>, String> {
        if let Some(unread) = &self.unread {
            return Err(unread.clone());
        }
        let (Some(bot), Some(person)) = (&self.record.bot, &self.record.person) else {
            return Ok(Vec::new());
        };
        let who = match &person.username {
            Some(username) => format!("{} (@{username})", person.name),
            None => person.name.clone(),
        };
        let state = if self.revoked {
            State::Failed(
                "Telegram does not take the bot's token any more. Disconnect, then add it again."
                    .to_owned(),
            )
        } else if let Some(trouble) = &self.trouble {
            State::Failed(trouble.clone())
        } else {
            State::Connected
        };
        Ok(vec![Connection {
            account: Some(format!("@{}", bot.username)),
            icon: "send".to_owned(),
            color: Some("#229ed9".to_owned()),
            state,
            on: Some(self.record.on),
            facts: vec![
                Fact::new("Who writes", who),
                Fact::new("Listens", format!("While {} is open", self.title)),
                Fact::new("Permissions", "You answer them here, never in Telegram"),
                Fact::new("Privacy", "Telegram can read what you both write"),
            ],
            ..Connection::new(CHANNEL, CHANNEL, "Telegram")
        }])
    }

    /// Whether that differs from the last time this was asked.
    pub(super) fn relisted(&mut self) -> bool {
        let listed = Some(self.connected());
        if listed == self.listed {
            return false;
        }
        self.listed = listed;
        true
    }

    pub(super) fn act(&mut self, act: Act) -> Result<(), String> {
        match act {
            Act::Turn(on) => {
                let before = (self.record.on, self.record.busy, self.record.since);
                if on && !self.record.on {
                    self.record.since = now();
                }
                self.record.on = on;
                // No answer is owed once it is off.
                self.record.busy &= on;
                if let Err(error) = self.save() {
                    (self.record.on, self.record.busy, self.record.since) = before;
                    return Err(error);
                }
                if !on {
                    // What came with this is not acted on either.
                    self.listening = None;
                    self.hush();
                }
                Ok(())
            },
            Act::Disconnect => self.forget(),
            _ => Err("Telegram can't do that.".to_owned()),
        }
    }
}
