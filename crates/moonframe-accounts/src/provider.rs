//! The provider's own thread: who is signed in, who may ask what, which
//! requests wait on the user, and what goes out as `app.accounts`. The
//! network is a thread per request, whose answer wakes this one.

// keep-sorted start
mod agents;
mod connected;
mod inside;
mod reads;
mod show;
mod sign;
mod work;
// keep-sorted end

#[cfg(test)]
pub(crate) use {agents::heard, show::masked};
pub use {
    agents::servers,
    inside::{Read, read, signed_in},
};

use {
    self::{
        agents::Passes,
        show::shown,
        work::{Spawn, thread},
    },
    crate::{
        fetch::{Answer, Fetch, network},
        keep::{Keep, Record, Secrets, hex},
        service::{ALL, Call, Method, Need, Service, find},
    },
    moonframe_connections::{Act, Added, Connection, shared},
    moonframe_core::{Data, chat_window},
    moonframe_http_cache::{Cache, Disk},
    moonframe_providers::{
        Handle, Mods, Native, Origin, from_json, mcp::socket::Listening, to_json,
    },
    secrecy::SecretString,
    serde_json::Value,
    std::{
        collections::{BTreeMap, BTreeSet},
        path::PathBuf,
        sync::{
            Arc, Weak,
            mpsc::{Receiver, Sender, channel},
        },
        time::{Duration, Instant},
    },
};

/// How long a request waits on the user.
pub(crate) const PATIENCE: Duration = Duration::from_secs(600);
/// Longest it waits in all: whether the chat may use the account, then
/// whether it may make that change.
pub(crate) const LONGEST: Duration = Duration::from_secs(1200);
/// Most requests of one party waiting or under way.
pub(crate) const MAX_AT_ONCE: usize = 16;
/// A change is shown whole or not made, so the user sees all of it.
pub(crate) const MAX_SHOWN: usize = 20_000;

pub fn native() -> Box<dyn Native> {
    agents::starting(true);
    let mut accounts = Accounts::new(network(), None);
    accounts.answers_at = Disk::default_root();
    Box::new(accounts)
}

/// Who hears an answer.
pub(crate) enum Asker {
    // keep-sorted start
    /// Its tool, which waits while the `Weak` has its `Arc`.
    Agent(Sender<Result<Value, String>>, Weak<()>),
    /// The app's own Rust.
    Inside(inside::Told),
    Mod {
        to: String,
        id: Data,
        origin: Origin,
    },
    // keep-sorted end
}

impl Asker {
    /// Whether nobody hears the answer any more: an agent told that it
    /// failed may ask again, so what it asked must not be done as well.
    fn gone(&self) -> bool {
        matches!(self, Self::Agent(_, waits) if waits.strong_count() == 0)
    }
}

pub(crate) enum Event {
    // keep-sorted start
    /// What the user did to an account in the app's Settings.
    Act {
        id: String,
        act: Act,
        reply: Sender<Result<(), String>>,
    },
    /// An agent's tool, for the window its pass names.
    Asked {
        party: String,
        tool: String,
        args: Value,
        asker: Asker,
    },
    /// A token, tried.
    Checked {
        service: &'static Service,
        attempt: u64,
        token: SecretString,
        result: Result<Answer, String>,
    },
    /// The app's Settings ask how much is kept of an account.
    Disk {
        id: String,
        reply: Sender<Result<Option<u64>, String>>,
    },
    Fetched {
        sent: Sent,
        asker: Asker,
        result: Result<Answer, String>,
    },
    /// The app's own Rust reads with an account.
    Inside {
        service: String,
        path: String,
        told: inside::Told,
    },
    /// The app's Settings ask which accounts there are.
    Listed(Sender<Result<Vec<Connection>, String>>),
    // keep-sorted end
}

/// A request under way.
pub(crate) struct Sent {
    party: String,
    service: &'static Service,
    /// The token it went with ([`Standing::epoch`]).
    epoch: u64,
    /// When it was made, by `serial`.
    at: u64,
}

/// A request waiting on the user.
struct Waiting {
    party: String,
    service: &'static Service,
    call: Call,
    asker: Asker,
    until: Instant,
    /// However many questions it takes, no later than this.
    last: Instant,
    /// The question that lets it go.
    ask: u64,
}

struct Ask {
    id: u64,
    party: String,
    service: &'static Service,
    /// What it would do, for a change: asked for that request alone.
    change: Option<String>,
}

/// Where a service's sign-in stands, besides the token kept.
#[derive(Default)]
struct Standing {
    /// Trying a token: which attempt, and who pasted it.
    trying: Option<(u64, Asker)>,
    error: Option<String>,
    /// The service refused the token it had taken before.
    expired: bool,
    /// Counts the tokens it had: an answer to an earlier one says nothing
    /// of this one.
    epoch: u64,
}

pub(crate) struct Accounts {
    fetch: Fetch,
    /// Where answers to reads are kept, once it starts; `None` keeps none.
    pub(crate) answers_at: Option<PathBuf>,
    answers: Option<Arc<Cache>>,
    keep: Option<Box<dyn Keep>>,
    record: Record,
    /// Why the record could not be read; it is then never written over.
    unread: Option<String>,
    /// Why what the user last changed is not saved: the next launch would
    /// not know of it.
    unsaved: Option<String>,
    /// Taken back while the record could not be read: goes from it once it
    /// is.
    owed: Vec<(String, Option<String>)>,
    standing: BTreeMap<&'static str, Standing>,
    waiting: Vec<Waiting>,
    asks: Vec<Ask>,
    /// Said no to, until the user allows it or the app quits.
    denied: BTreeSet<(String, String)>,
    /// Requests under way, by party.
    busy: BTreeMap<String, usize>,
    /// When a party with requests under way last lost an account, by
    /// `serial`: what was asked before then is not told.
    taken: BTreeMap<(String, String), u64>,
    serial: u64,
    /// Which of the providers started in this process it is.
    number: u64,
    signers: Mods,
    /// Our own apps, as the shell mounts them (`linear#shown`): each uses the
    /// accounts as its mod, and may make a change on the user's click.
    apps: Vec<String>,
    /// The same mods, by name, to tell what a change would send.
    shells: Vec<String>,
    untold: bool,
    sender: Sender<Event>,
    events: Receiver<Event>,
    /// How work gets a thread: a test's may refuse one.
    pub(crate) spawns: Spawn,
    listening: Option<Listening>,
    /// In the app's connections while it runs.
    added: Option<Added>,
    passes: Passes,
    published: Value,
}

impl Accounts {
    /// `keep` stands in for the provider's own secrets.
    pub(crate) fn new(fetch: Fetch, keep: Option<Box<dyn Keep>>) -> Self {
        let (sender, events) = channel();
        Self {
            fetch,
            answers_at: None,
            answers: None,
            keep,
            record: Record::default(),
            unread: None,
            unsaved: None,
            owed: Vec::new(),
            standing: BTreeMap::new(),
            waiting: Vec::new(),
            asks: Vec::new(),
            denied: BTreeSet::new(),
            busy: BTreeMap::new(),
            taken: BTreeMap::new(),
            serial: 0,
            number: 0,
            signers: Mods::default(),
            apps: Vec::new(),
            shells: Vec::new(),
            untold: false,
            sender,
            events,
            spawns: thread,
            listening: None,
            added: None,
            passes: Passes::default(),
            published: Value::Null,
        }
    }

    fn standing(&mut self, service: &Service) -> &mut Standing {
        self.standing.entry(service.id).or_default()
    }

    fn load(&mut self) {
        let Some(keep) = &self.keep else {
            return;
        };
        match Record::load(keep.as_ref()) {
            Ok(record) => {
                let secret = std::mem::replace(&mut self.record, record).secret;
                if self.record.secret.is_empty() {
                    self.record.secret = secret;
                }
                self.unread = None;
                self.renew_passes();
                let owed = std::mem::take(&mut self.owed);
                for (party, service) in &owed {
                    self.record
                        .grants
                        .retain(|key| !names(key, party, service.as_deref()));
                }
                if !owed.is_empty() {
                    self.keep_or_warn();
                }
            },
            Err(error) => self.unread = Some(error),
        }
    }

    fn save(&mut self) -> Result<(), String> {
        if let Some(unread) = &self.unread {
            return Err(unread.clone());
        }
        if let Some(keep) = &self.keep {
            self.record.save(keep.as_ref())?;
        }
        self.unsaved = None;
        Ok(())
    }

    fn next(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    /// Answers `asker` with a request's outcome.
    fn answer(host: &Handle, asker: Asker, result: Result<Value, String>) {
        match asker {
            // It may have given up waiting.
            Asker::Agent(sender, _) => drop(sender.send(result)),
            Asker::Inside(told) => told(result),
            Asker::Mod { to, id, origin } => {
                let (ok, fields) = match result {
                    Ok(answer) => match from_json(&answer) {
                        Ok(Data::Map(fields)) => (true, Data::Map(fields)),
                        Ok(_) => (true, Data::map([("body", Data::Nil)])),
                        Err(_) => {
                            let error = "the answer is too large for a window; ask for less";
                            (false, Data::map([("error", error.into())]))
                        },
                    },
                    Err(error) => (false, Data::map([("error", error.into())])),
                };
                let mut told = vec![("reply".to_owned(), id), ("ok".to_owned(), ok.into())];
                if let Data::Map(fields) = fields {
                    told.extend(
                        fields
                            .iter()
                            .map(|(key, value)| (key.clone(), value.clone())),
                    );
                }
                host.send_to_origin(origin, &to, Data::map(told));
            },
        }
    }

    /// What `party` asked, once: made now, or waiting on the user.
    /// `clicked` when one of our apps asks, which does on the user's click.
    fn take(&mut self, host: &Handle, party: &str, request: &Value, asker: Asker, clicked: bool) {
        match self.read(party, request, clicked) {
            Err(error) => Self::answer(host, asker, Err(error)),
            Ok((service, call, _)) if request["stored"] == true => {
                Self::answer(host, asker, self.stored(party, service, &call));
            },
            Ok((service, call, need)) => {
                // Held to what it may use at all, as a reading is.
                let need = if clicked && service.by_click {
                    Need::Read
                } else {
                    need
                };
                let last = Instant::now() + LONGEST;
                self.route(host, party, service, call, need, asker, last);
            },
        }
    }

    fn read(
        &self,
        party: &str,
        request: &Value,
        clicked: bool,
    ) -> Result<(&'static Service, Call, Need), String> {
        let id = request["account"].as_str().unwrap_or_default();
        let service = find(id).ok_or_else(|| {
            let ids: Vec<&str> = ALL.iter().map(|service| service.id).collect();
            format!("no account `{id}`; there are {}", ids.join(", "))
        })?;
        let body = match &request["body"] {
            Value::Null => None,
            Value::String(text) => {
                Some(serde_json::from_str(text).map_err(|error| format!("`body`: {error}"))?)
            },
            body => Some(body.clone()),
        };
        let method = match request["method"].as_str() {
            Some(name) => Method::named(name)
                .ok_or_else(|| format!("`method` is GET, POST or PUT, not `{name}`"))?,
            None if body.is_some() => Method::Post,
            None => Method::Get,
        };
        let call = Call {
            method,
            path: request["path"].as_str().unwrap_or_default().to_owned(),
            body,
        };
        let need = service.need(&call)?;
        if self.is_denied(party, service) {
            return Err(format!(
                "the user said no to this chat using their {} account; they can allow it in Settings, Connections",
                service.name
            ));
        }
        let waiting = self.waiting.iter().filter(|one| one.party == party).count();
        if waiting + self.busy.get(party).copied().unwrap_or_default() >= MAX_AT_ONCE {
            return Err("too many requests at once; wait for their answers".to_owned());
        }
        // What the user clicked in our own app they wrote there, and are not
        // asked about: nothing has to fit in a question.
        let unasked = clicked && service.by_click && self.is_ready(party, service);
        if matches!(need, Need::Change(_)) && !unasked && shown(&call).len() > MAX_SHOWN {
            return Err(
                "the user has to read what a change sends, and this is too long to show; send less at once"
                    .to_owned(),
            );
        }
        Ok((service, call, need))
    }

    /// The mod of ours that `from` is the shown app of, if it is one.
    fn app(&self, from: &str) -> Option<String> {
        let shown = from.split('/').next().unwrap_or(from);
        let (name, _) = shown.split_once('#')?;
        (self.apps.iter().any(|app| app == shown)).then(|| name.to_owned())
    }

    /// Whether the user let `party` use the account, and is signed in to it.
    fn is_ready(&self, party: &str, service: &Service) -> bool {
        let grant = (party.to_owned(), service.id.to_owned());
        self.record.grants.contains(&grant) && self.record.accounts.contains_key(service.id)
    }

    fn is_denied(&self, party: &str, service: &Service) -> bool {
        self.denied
            .contains(&(party.to_owned(), service.id.to_owned()))
    }

    /// Makes `call` when the user let it be made, else asks, until `last`.
    #[allow(clippy::too_many_arguments)]
    fn route(
        &mut self,
        host: &Handle,
        party: &str,
        service: &'static Service,
        call: Call,
        need: Need,
        asker: Asker,
        last: Instant,
    ) {
        let ready = self.is_ready(party, service);
        let change = match need {
            Need::Read if ready => {
                self.request(host, party, service, call, asker);
                return;
            },
            // First whether it may use the account at all.
            _ if !ready => None,
            Need::Read => None,
            Need::Change(what) => Some(what),
        };
        let open = self
            .asks
            .iter()
            .find(|ask| {
                change.is_none()
                    && ask.change.is_none()
                    && ask.party == party
                    && ask.service.id == service.id
            })
            .map(|ask| ask.id);
        let ask = open.unwrap_or_else(|| {
            let id = self.next();
            self.asks.push(Ask {
                id,
                party: party.to_owned(),
                service,
                change,
            });
            self.untold = true;
            id
        });
        self.waiting.push(Waiting {
            party: party.to_owned(),
            service,
            call,
            asker,
            until: last.min(Instant::now() + PATIENCE),
            last,
            ask,
        });
    }

    /// Makes `call`, on a thread of its own.
    fn request(
        &mut self,
        host: &Handle,
        party: &str,
        service: &'static Service,
        call: Call,
        asker: Asker,
    ) {
        let Some(account) = self.record.accounts.get(service.id) else {
            Self::answer(
                host,
                asker,
                Err(format!("not signed in to {}", service.name)),
            );
            return;
        };
        let token = account.token.clone();
        let reads = self.reads(service, &call, &token);
        let sent = Sent {
            party: party.to_owned(),
            service,
            epoch: self.standing(service).epoch,
            at: self.next(),
        };
        *self.busy.entry(party.to_owned()).or_default() += 1;
        self.spawn(host, move |fetch| {
            let result = reads.make(fetch, service, &call, &token);
            Event::Fetched {
                sent,
                asker,
                result,
            }
        });
    }

    /// The user's answer to the question `id`.
    fn decide(&mut self, host: &Handle, id: u64, allow: bool) {
        let Some(at) = self.asks.iter().position(|ask| ask.id == id) else {
            return;
        };
        let signed_in = self
            .asks
            .get(at)
            .is_some_and(|ask| self.record.accounts.contains_key(ask.service.id));
        // Nothing to allow yet: the question stays until they signed in.
        if allow && !signed_in {
            return;
        }
        let ask = self.asks.remove(at);
        let (held, rest) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|one| one.ask == id);
        self.waiting = rest;
        let key = (ask.party.clone(), ask.service.id.to_owned());
        if ask.change.is_none() {
            if allow {
                self.denied.remove(&key);
                self.record.grants.insert(key);
                self.keep_or_warn();
            } else {
                self.denied.insert(key);
            }
        }
        let held: Vec<Waiting> = held;
        for one in held {
            if one.asker.gone() {
                continue;
            }
            if !allow {
                let error = match &ask.change {
                    Some(what) => format!("the user said no; it did not {what}"),
                    None => format!(
                        "the user said no to this chat using their {} account",
                        ask.service.name
                    ),
                };
                Self::answer(host, one.asker, Err(error));
            } else if ask.change.is_some() {
                self.request(host, &one.party, one.service, one.call, one.asker);
            } else {
                // Allowed to read; a change still asks for itself.
                match one.service.need(&one.call) {
                    Ok(need) => {
                        let (asker, last) = (one.asker, one.last);
                        self.route(host, &one.party, one.service, one.call, need, asker, last);
                    },
                    Err(error) => Self::answer(host, one.asker, Err(error)),
                }
            }
        }
    }

    /// Saves what changed; when it can't, it holds until the app quits, and
    /// `app.accounts.unsaved` says so.
    fn keep_or_warn(&mut self) {
        if let Err(error) = self.save() {
            tracing::warn!("accounts: what you changed lasts until the app quits: {error}");
            self.unsaved = Some(error);
        }
    }

    /// Tries once more to save what could not be.
    fn save_again(&mut self) {
        if self.unread.is_some() {
            self.load();
        }
        self.keep_or_warn();
    }

    /// Takes back what `party` may use: one account, or all.
    fn revoke(&mut self, host: &Handle, party: &str, service: Option<&str>) {
        let gone = |key: &(String, String)| names(key, party, service);
        let before = self.record.grants.len();
        self.record.grants.retain(|key| !gone(key));
        self.denied.retain(|key| !gone(key));
        if self.busy.contains_key(party) {
            let now = self.next();
            for one in ALL {
                let key = (party.to_owned(), one.id.to_owned());
                if gone(&key) {
                    self.taken.insert(key, now);
                }
            }
        }
        if self.unread.is_some() {
            self.owed
                .push((party.to_owned(), service.map(str::to_owned)));
            self.save_again();
        } else if self.record.grants.len() != before {
            self.keep_or_warn();
        }
        self.drop_waiting(host, "the user took the account back", |one| {
            one.party == party && service.is_none_or(|service| one.service.id == service)
        });
    }

    /// Answers the waiting requests `which` picks with `error`, and closes
    /// questions nothing waits on any more.
    fn drop_waiting(&mut self, host: &Handle, error: &str, which: impl Fn(&Waiting) -> bool) {
        let (gone, rest) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|one| which(one));
        self.waiting = rest;
        let gone: Vec<Waiting> = gone;
        for one in gone {
            Self::answer(host, one.asker, Err(error.to_owned()));
        }
        let waiting = &self.waiting;
        self.asks
            .retain(|ask| waiting.iter().any(|one| one.ask == ask.id));
    }

    fn fetched(&mut self, host: &Handle, sent: Sent, asker: Asker, result: Result<Answer, String>) {
        let Sent {
            party,
            service,
            epoch,
            at,
        } = sent;
        let key = (party, service.id.to_owned());
        let taken = self.taken.get(&key).is_some_and(|taken| *taken > at);
        if let Some(busy) = self.busy.get_mut(&key.0) {
            *busy = busy.saturating_sub(1);
            if *busy == 0 {
                self.busy.remove(&key.0);
                self.taken.retain(|(party, _), _| *party != key.0);
            }
        }
        let current = self.standing(service).epoch == epoch;
        let result = match result {
            Ok(Answer { status: 401, .. }) => {
                if current && self.record.accounts.contains_key(service.id) {
                    // The grants stay: the same person signs in again.
                    self.record.accounts.remove(service.id);
                    self.keep_or_warn();
                    let standing = self.standing(service);
                    standing.epoch += 1;
                    standing.expired = true;
                    self.forget_answers(service);
                }
                Err(format!(
                    "{} no longer takes the sign-in; the user has to sign in again",
                    service.name
                ))
            },
            // Signed out while it was under way: nothing of it is told.
            Ok(_) if !current => Err("the user signed out".to_owned()),
            Ok(_) if taken => Err("the user took the account back".to_owned()),
            Ok(answer) => Ok(reads::told(answer)),
            Err(error) => Err(error),
        };
        Self::answer(host, asker, result);
    }

    fn drain(&mut self, host: &Handle) {
        let events: Vec<Event> = self.events.try_iter().collect();
        for event in events {
            match event {
                // Settings may have stopped waiting.
                Event::Act { id, act, reply } => drop(reply.send(self.act(host, &id, act))),
                Event::Disk { id, reply } => drop(reply.send(Ok(self.record.size(&id)))),
                Event::Inside {
                    service,
                    path,
                    told,
                } => self.inside(host, &service, path, told),
                Event::Listed(reply) => drop(reply.send(self.connected())),
                Event::Asked {
                    party,
                    tool,
                    args,
                    asker,
                } => self.agent(host, &party, &tool, &args, asker),
                Event::Checked {
                    service,
                    attempt,
                    token,
                    result,
                } => self.checked(host, service, attempt, token, result),
                Event::Fetched {
                    sent,
                    asker,
                    result,
                } => self.fetched(host, sent, asker, result),
            }
        }
    }

    /// Ends what waited too long, as of `now`.
    pub(crate) fn expire(&mut self, host: &Handle, now: Instant) {
        let over = |one: &Waiting| one.until <= now || one.asker.gone();
        if self.waiting.iter().any(over) {
            self.drop_waiting(host, "the user has not answered", over);
        }
    }

    /// What only the mods in `accounts` may say.
    fn manage(&mut self, host: &Handle, from: &str, message: &Value) {
        let asker = Asker::Mod {
            to: from.to_owned(),
            id: from_json(&message["id"]).unwrap_or(Data::Nil),
            origin: host.origin(),
        };
        if let Some(id) = message["answer"].as_u64() {
            self.decide(host, id, message["allow"] == true);
        } else if let Some(party) = message["revoke"].as_str() {
            self.revoke(host, party, message["account"].as_str());
        } else if message["details"] == true {
            self.untold = true;
            host.wake();
        } else if message["save"] == true {
            self.save_again();
        } else if let Some(service) = message["account"].as_str().and_then(find) {
            if let Some(party) = message["allow"].as_str() {
                let key = (party.to_owned(), service.id.to_owned());
                self.denied.remove(&key);
                self.record.grants.insert(key);
                self.keep_or_warn();
            } else if let Some(token) = message["token"].as_str() {
                self.sign_in(host, service, token, asker);
            } else if message["cancel"] == true {
                self.cancel(host, service);
                Self::signed(host, asker, "cancel", Ok(None));
            } else if message["sign_out"] == true {
                self.sign_out(host, service, asker);
            }
        }
    }
}

/// Whether the grant `key` is `party`'s, for `service` or any.
fn names(key: &(String, String), party: &str, service: Option<&str>) -> bool {
    key.0 == party && service.is_none_or(|service| key.1 == service)
}

/// The mod that speaks: `window-7#shown/table#1` is `window-7`, which only
/// the shell mounts under its own name ([`chat_window`]). Any mod may mount
/// another one's instance, with props of its choosing, so such an instance
/// is nobody the user allowed.
pub(crate) fn party(from: &str) -> Option<&str> {
    let owner = from.split('/').next().unwrap_or(from);
    match owner.split_once('#') {
        None => Some(owner),
        Some((name, _)) => chat_window(name).then_some(name),
    }
}

impl Native for Accounts {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.signers = Mods::from_settings(host.settings(), "accounts");
        let settings = to_json(host.settings());
        let names = |key: &str| {
            let names = settings[key].as_array().into_iter().flatten();
            names
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect()
        };
        self.shells = names("accounts");
        self.apps = names("apps");
        if self.keep.is_none() {
            self.keep = Some(Box::new(Secrets(host.clone())));
        }
        self.load();
        if let Some(at) = self.answers_at.take() {
            self.open_answers(at);
        }
        if self.record.secret.is_empty() {
            let mut bytes = [0; 32];
            getrandom::fill(&mut bytes).map_err(|error| format!("no randomness: {error}"))?;
            self.record.secret = hex(&bytes);
            self.keep_or_warn();
        }
        // Windows still can where agents' tools can't ask.
        if let Err(error) = self.listen(host) {
            tracing::info!("accounts: agents have no tools for them: {error}");
        }
        agents::starting(false);
        let settings = connected::Settings::new(self.sender.clone(), host.clone());
        self.added = Some(shared().add(connected::SERVICE, settings));
        self.serve_inside(host);
        self.publish(host);
        Ok(())
    }

    /// Only a request waiting on the user runs out by the clock.
    fn needs_tick(&self) -> bool {
        !self.waiting.is_empty()
    }

    fn tick(&mut self, host: &Handle) {
        self.drain(host);
        self.expire(host, Instant::now());
        self.publish(host);
        self.tell(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
        if message["request"].is_object() {
            let asker = Asker::Mod {
                to: from.to_owned(),
                id: from_json(&message["id"]).unwrap_or(Data::Nil),
                origin: host.origin(),
            };
            let app = self.app(from);
            match app.as_deref().or_else(|| party(from)) {
                Some(party) => {
                    self.take(host, party, &message["request"], asker, app.is_some());
                },
                None => {
                    let error = "a mounted copy of a mod can't use accounts; ask from the mod";
                    Self::answer(host, asker, Err(error.to_owned()));
                },
            }
            if self.untold {
                host.wake();
            }
        } else if self.signers.allows(from) {
            self.manage(host, from, &message);
            if self.untold {
                host.wake();
            }
        }
        self.publish(host);
    }
}
