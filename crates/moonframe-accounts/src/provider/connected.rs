//! The accounts as the app's connections: what its Settings list, and what
//! the user does there.

use {
    super::{Accounts, Event},
    crate::service::{ALL, find},
    moonframe_connections::{Act, Connection, Reader, Service, State, Who},
    moonframe_providers::Handle,
    std::{
        sync::{
            Mutex,
            mpsc::{Sender, channel},
        },
        time::Duration,
    },
};

pub(super) const SERVICE: &str = "accounts";
/// How long Settings waits for the provider's thread to list them.
const LISTS: Duration = Duration::from_secs(5);
/// And to do what the user asked: the Keychain may ask them first, and a
/// change made after Settings gave up would show as one that failed.
const ACTS: Duration = Duration::from_secs(300);

pub(super) struct Settings {
    events: Mutex<Sender<Event>>,
    host: Handle,
}

impl Settings {
    pub(super) fn new(events: Sender<Event>, host: Handle) -> Self {
        Self {
            events: Mutex::new(events),
            host,
        }
    }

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
            .map_err(|_| "The accounts do not answer.".to_owned())?
    }
}

impl Service for Settings {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        self.ask(LISTS, Event::Listed)
    }

    fn act(&self, id: &str, act: Act) -> Result<(), String> {
        let id = id.to_owned();
        self.ask(ACTS, |reply| Event::Act { id, act, reply })
    }

    fn disk(&self, id: &str) -> Option<u64> {
        let id = id.to_owned();
        self.ask(LISTS, |reply| Event::Disk { id, reply }).ok()?
    }
}

impl Accounts {
    /// The accounts signed in to, and those whose sign-in ran out.
    pub(crate) fn connected(&self) -> Result<Vec<Connection>, String> {
        if let Some(unread) = &self.unread {
            return Err(unread.clone());
        }
        let listed = ALL.iter().filter_map(|service| {
            let account = self.record.accounts.get(service.id);
            let expired = (self.standing.get(service.id)).is_some_and(|one| one.expired);
            if account.is_none() && !expired {
                return None;
            }
            let readers = |set: &std::collections::BTreeSet<(String, String)>, allowed| {
                set.iter()
                    .filter(|(_, id)| id == service.id)
                    .map(|(party, _)| Reader {
                        who: Who::Part(party.clone()),
                        allowed,
                    })
                    .collect::<Vec<_>>()
            };
            let mut all = readers(&self.record.grants, true);
            all.extend(readers(&self.denied, false));
            all.sort_by(|a, b| a.who.cmp(&b.who));
            Some(Connection {
                account: account.and_then(|account| account.login.clone()),
                icon: service.icon.to_owned(),
                state: if account.is_some() {
                    State::Connected
                } else {
                    State::SignIn
                },
                form: true,
                readers: all,
                ..Connection::new(service.id, SERVICE, service.name)
            })
        });
        Ok(listed.collect())
    }

    /// What the user did to the account `id` in Settings.
    pub(crate) fn act(&mut self, host: &Handle, id: &str, act: Act) -> Result<(), String> {
        let service = find(id).ok_or("this account is not here any more")?;
        match act {
            Act::Allow {
                who: Who::Part(party),
                allowed,
            } => {
                let key = (party.clone(), service.id.to_owned());
                if allowed {
                    self.denied.remove(&key);
                    self.record.grants.insert(key);
                    self.keep_or_warn();
                } else {
                    self.revoke(host, &party, Some(service.id));
                    // It stays in the list, to be allowed again.
                    self.denied.insert(key);
                }
                match &self.unsaved {
                    Some(why) => Err(format!("This lasts until the app quits: {why}")),
                    None => Ok(()),
                }
            },
            Act::Disconnect => self.end(host, service),
            _ => Err("an account can't do that".to_owned()),
        }
    }
}
