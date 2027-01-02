//! The log, and what feeds it: sources, their pushes and what is read back.
//! It knows nobody: who may read what is [`crate::provider`]'s to say.

use {
    crate::{
        event::{Event, State, kept_as},
        keys, kinds,
        log::{Added, Log},
        pull, push,
        relay::{Identity, Relay},
        signed::{Nobody, SignedIn},
        source::{self, Kind, Private, Source, Via, short, text},
        store, time,
    },
    serde_json::{Value, json},
    std::collections::{BTreeMap, VecDeque},
};

/// Sources at once.
const MOST_SOURCES: usize = 12;
/// A quiet this long between two calls means the computer slept: connections
/// may be dead without having ended.
const SLEPT: u64 = 90;
/// Repositories one source reads.
const MOST_REPOS: usize = 10;

/// A source with what is only known while the app runs.
pub(crate) struct Live {
    pub source: Source,
    pub private: Private,
    /// Read back at this time, or as soon as it can be.
    pub due: u64,
    pub error: Option<String>,
    /// Nobody can say what happened between these.
    pub gap: Option<(u64, u64)>,
}

pub(crate) struct Engine {
    pub sources: Vec<Live>,
    pub log: Log,
    pub relay: Relay,
    pub streams: BTreeMap<String, push::Stream>,
    pub pulling: Option<pull::Pulling>,
    /// Failed runs whose jobs are to be asked for.
    pub details: VecDeque<(String, String)>,
    /// GitHub, with the account the user signed in to.
    pub github: Box<dyn SignedIn>,
    pub signed: bool,
    snoozed: BTreeMap<String, u64>,
    /// When it was last called, and when the sources were last written down.
    pub called: u64,
    pub kept: u64,
    /// Counts requests: an answer to an earlier one is dropped.
    pub rounds: u64,
    standing: usize,
    pub error: Option<String>,
    /// Something a reader may see did.
    pub changed: bool,
}

impl Default for Engine {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            log: Log::default(),
            relay: Relay::default(),
            streams: BTreeMap::new(),
            pulling: None,
            details: VecDeque::new(),
            github: Box::new(Nobody),
            signed: false,
            snoozed: BTreeMap::new(),
            called: 0,
            kept: 0,
            rounds: 0,
            standing: 0,
            error: None,
            changed: false,
        }
    }
}

/// What one reader sees of the log.
pub(crate) struct Look<'a> {
    /// Only lines with these words.
    pub words: &'a str,
    /// The sources it may read.
    pub sees: &'a dyn Fn(&str) -> bool,
}

impl Engine {
    /// Reads what was kept. `relay` is the host webhooks come through.
    pub fn start(relay: &str, github: Box<dyn SignedIn>) -> Result<Self, String> {
        let now = time::now();
        let mut sources = Vec::new();
        for source in store::sources()? {
            let private = store::private(&source.id)?;
            let lost = "Its address is no longer in the keyring: remove it and add it again.";
            let error = private.is_none().then(|| lost.to_owned());
            sources.push(Live {
                source,
                private: private.unwrap_or_default(),
                due: 0,
                error,
                gap: None,
            });
        }
        // Nobody is asked for their keyring before they connected anything.
        let on_relay = sources.iter().any(|live| live.source.via == Via::Relay);
        let identity = if on_relay {
            store::identity()?
        } else {
            None
        };
        Ok(Self {
            sources,
            log: store::events()?,
            relay: Relay::new(relay, identity),
            snoozed: store::snoozed()?,
            signed: github.ready(),
            github,
            called: now,
            kept: now,
            changed: true,
            ..Self::default()
        })
    }

    /// Whether there is anything to read, or that could become so.
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty() && self.log.is_empty()
    }

    /// Does what is due: connects, reads back.
    pub fn go_on(&mut self, now: u64) {
        if now.saturating_sub(self.called) > SLEPT && !self.sources.is_empty() {
            self.woke(now);
        }
        self.called = now;
        let signed = self.github.ready();
        if std::mem::replace(&mut self.signed, signed) != signed {
            let github = (self.sources.iter_mut()).filter(|live| live.source.kind == Kind::Github);
            github.for_each(|live| live.due = 0);
        }
        self.connect(now);
        self.read_back(now);
        let standing = self.log.standing(now).len();
        // One whose time is up is no longer held against its branch.
        if standing != self.standing {
            (self.standing, self.changed) = (standing, true);
        }
        if self.snoozed.values().any(|until| *until <= now) {
            self.snoozed.retain(|_, until| *until > now);
            self.changed = true;
        }
    }

    /// Whether `live` is read back with a sign-in of the user's.
    pub fn signs(&self, live: &Live) -> bool {
        match live.source.kind {
            Kind::Github => self.signed,
            _ => live.private.token.is_some(),
        }
    }

    /// The log as one reader sees it. Times are unix seconds.
    pub fn view(&self, look: &Look<'_>, now: u64) -> Value {
        let mut problems = self.log.problems(now, look.sees);
        for one in &mut problems {
            let until = one["id"].as_str().and_then(|id| self.snoozed.get(id));
            if let Some(until) = until {
                one["snoozed"] = json!(until);
            }
        }
        let sources = (self.sources.iter()).filter(|live| (look.sees)(&live.source.id));
        let sources: Vec<Value> = sources
            .map(|live| {
                let (status, trouble) = self.status(live);
                json!({
                    "id": live.source.id, "kind": live.source.kind, "title": live.source.title,
                    "status": status, "error": trouble,
                    "gap": live.gap.map(|(from, to)| json!({ "from": from, "to": to })),
                })
            })
            .collect();
        plain(json!({
            "problems": problems, "lines": self.log.lines(look.words, look.sees), "sources": sources,
        }))
    }

    /// How a source stands, in a word, and what is wrong with it.
    pub fn status(&self, live: &Live) -> (&'static str, Option<String>) {
        let source = &live.source;
        let connected = self.connected(live);
        let trouble = live.error.clone().or_else(|| match source.via {
            Via::Relay if !connected => self.relay.error.clone(),
            Via::Ntfy if !connected => {
                let stream = self.streams.get(self.channel(live));
                stream.and_then(|one| one.error.clone())
            },
            _ => None,
        });
        let status = match (connected, source.heard > 0, &trouble) {
            (_, _, Some(_)) => "error",
            (true, true, None) => "live",
            // It listens, and nothing has come: the other end may not be set up.
            (true, false, None) => "waiting",
            (false, _, None) => "connecting",
        };
        (status, trouble)
    }

    /// The sources for the page where the user connects them, with the address
    /// and the secret of the one in `setup` alone.
    pub fn managed(&self, setup: Option<&str>) -> Value {
        let sources: Vec<Value> = (self.sources.iter())
            .map(|live| {
                let (source, (status, trouble)) = (&live.source, self.status(live));
                json!({
                    "id": source.id, "kind": source.kind, "title": source.title, "via": source.via,
                    "status": status, "error": trouble, "repos": source.repos, "base": source.base,
                    "reads": self.reads(live), "signed": self.signs(live),
                })
            })
            .collect();
        let mut out = json!({ "sources": sources, "error": self.error, "github": self.signed });
        let shown = (self.sources.iter()).find(|live| setup == Some(&live.source.id));
        if let Some(live) = shown {
            out["setup"] = json!({
                "id": live.source.id, "kind": live.source.kind, "title": live.source.title,
                "url": self.address(live), "secret": live.private.secret,
            });
        }
        plain(out)
    }

    /// The address its service is given.
    fn address(&self, live: &Live) -> Option<String> {
        if live.source.via == Via::Relay {
            return self.relay.address(&live.private.hook);
        }
        let plain = format!("https://{}/{}", live.source.server, live.private.topic);
        Some(match kinds::template(live.source.kind) {
            Some(template) => format!(
                "{plain}?template=yes&title=console&message={}",
                encoded(template)
            ),
            None => plain,
        })
    }

    /// Takes in events of a source: each is kept on disk before anyone is told
    /// it was heard.
    pub fn take(&mut self, source: &str, events: Vec<Event>, now: u64) -> Result<(), String> {
        for mut event in events {
            source.clone_into(&mut event.source);
            event.id = kept_as(source, &event.id);
            // A clock that is wrong elsewhere puts nothing in our future.
            event.at = event.at.min(now);
            // It is opened in a browser, and came from elsewhere.
            event.url = event
                .url
                .filter(|url| url.starts_with("https://") || url.starts_with("http://"));
            let (failed, id) = (event.state == State::Fail, event.id.clone());
            let Added::Kept(kept) = self.log.add(event) else {
                continue;
            };
            if let Some(Err(error)) = self.log.get(&kept).map(store::keep) {
                // Said again, it is to be kept then.
                self.log.remove(&kept);
                return Err(error);
            }
            if failed && self.details.len() < 10 {
                self.details.push_back((source.to_owned(), id));
            }
            self.changed = true;
        }
        self.log
            .trim(now)
            .iter()
            .for_each(|id| store::drop_event(id));
        Ok(())
    }

    pub fn keep_sources(&mut self) {
        self.kept = self.called;
        let all: Vec<&Source> = self.sources.iter().map(|live| &live.source).collect();
        if let Err(error) = store::set("sources", &all) {
            self.error = Some(format!("The sources are not kept: {error}"));
        }
    }

    /// Reads every service back now.
    pub fn refresh(&mut self) {
        self.sources.iter_mut().for_each(|live| live.due = 0);
    }

    /// The user saw that a time is missing.
    pub fn seen(&mut self, source: &str) {
        let of_it = (self.sources.iter_mut()).filter(|live| live.source.id == source);
        of_it.for_each(|live| live.gap = None);
        self.changed = true;
    }

    /// What the mod `by` says in the log. It is told from the services' own
    /// words, and from another mod's, by its name in the event's id.
    pub fn say(&mut self, by: &str, said: &Value, now: u64) -> Result<(), String> {
        let mut event = kinds::webhook::event(said, now);
        event.id = format!("say:{by}:{}", event.id);
        event.thing = format!("{by}/{}", event.thing);
        event.member = said["member"].as_str().map(|member| short(member, 60));
        event.value = said["value"].as_f64();
        event.percent = said["percent"] == true;
        self.take(source::LOCAL, vec![event], now)
    }

    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn snooze(&mut self, id: &str, hours: Option<f64>, now: u64) {
        match hours.filter(|hours| *hours > 0.0) {
            Some(hours) => self.snoozed.insert(
                id.to_owned(),
                now + (hours.min(24.0 * 30.0) * 3600.0) as u64,
            ),
            None => self.snoozed.remove(id),
        };
        self.changed = true;
        if let Err(error) = store::set("snoozed", &self.snoozed) {
            self.error = Some(error);
        }
    }

    pub fn add(&mut self, wanted: &Value, now: u64) -> Result<String, String> {
        if self.sources.len() >= MOST_SOURCES {
            return Err(format!("{MOST_SOURCES} sources at most: remove one first."));
        }
        let kind: Kind = serde_json::from_value(wanted["kind"].clone())
            .map_err(|_| "No such kind of source.")?;
        // ntfy counts what each address sends it, and GitHub's are everyone's.
        let usual = if matches!(kind, Kind::Github | Kind::Webhook) {
            Via::Relay
        } else {
            Via::Ntfy
        };
        let via = match kind {
            Kind::Github => Via::Relay,
            Kind::Ntfy => Via::Ntfy,
            _ => serde_json::from_value(wanted["via"].clone()).unwrap_or(usual),
        };
        let given =
            |key: &str| Some(text(wanted, key).trim().to_owned()).filter(|text| !text.is_empty());
        let name = |text: &String| {
            let plain = |one: char| one.is_ascii_alphanumeric() || "-_.".contains(one);
            !text.is_empty() && text.len() <= 100 && text.chars().all(plain)
        };
        let words = given("repos").unwrap_or_default();
        let repos: Vec<String> = words
            .split([',', ' ', '\n'])
            .map(|repo| {
                repo.trim()
                    .trim_start_matches("https://github.com/")
                    .trim_matches('/')
            })
            .filter(|repo| !repo.is_empty())
            .map(str::to_owned)
            .collect();
        let pair = |repo: &String| {
            repo.split_once('/')
                .is_some_and(|(a, b)| name(&a.to_owned()) && name(&b.to_owned()))
        };
        if kind == Kind::Github
            && (repos.is_empty() || repos.len() > MOST_REPOS || !repos.iter().all(pair))
        {
            return Err(format!(
                "Name one to {MOST_REPOS} repositories, as owner/name."
            ));
        }
        let base = given("base").map(|base| base.trim_end_matches('/').to_owned());
        if base
            .as_ref()
            .is_some_and(|base| !base.starts_with("http") || base.contains(['?', '#', '@', ' ']))
        {
            return Err("Grafana's address starts with https:// or http://.".to_owned());
        }
        let account = given("account");
        if account.as_ref().is_some_and(|id| !name(id)) {
            return Err("That is no Cloudflare account id.".to_owned());
        }
        let server = given("server").map_or_else(source::ntfy, |server| {
            server
                .trim_start_matches("https://")
                .trim_matches('/')
                .to_owned()
        });
        let topic = given("topic");
        if !name(&server) || topic.as_ref().is_some_and(|topic| !name(topic)) {
            return Err("An ntfy server is a host name, and a topic has no spaces.".to_owned());
        }
        if via == Via::Relay && !self.relay.identified() {
            // One of an earlier source, whose addresses stay good.
            let identity = match store::identity()? {
                Some(identity) => identity,
                None => {
                    let identity = Identity::new()?;
                    store::keep_identity(&identity)?;
                    identity
                },
            };
            self.relay.identify(identity);
        }
        let made = format!("console-{}", keys::token()?);
        let private = Private {
            topic: topic.unwrap_or(made),
            hook: keys::token()?,
            secret: keys::token()?,
            // GitHub is read with the account the user signed in to.
            token: given("token").filter(|_| kind != Kind::Github),
        };
        let id = format!("{kind:?}-{}", &keys::token()?[..8]).to_lowercase();
        let title = given("title").unwrap_or_else(|| match kind {
            Kind::Github => "GitHub".to_owned(),
            Kind::Ntfy => "ntfy".to_owned(),
            other => format!("{other:?}"),
        });
        store::keep_private(&id, &private)?;
        let source = Source {
            id: id.clone(),
            kind,
            title: short(&title, 40),
            via,
            repos,
            base,
            account,
            server,
            added: now,
            caught_up: 0,
            heard: 0,
            alive: 0,
        };
        self.sources.push(Live {
            source,
            private,
            due: 0,
            error: None,
            gap: None,
        });
        self.keep_sources();
        // The stream names its topics as it opens.
        self.reopen_streams();
        self.changed = true;
        Ok(id)
    }

    pub fn token(&mut self, id: &str, value: &str) -> Result<(), String> {
        let live = self
            .sources
            .iter_mut()
            .find(|live| live.source.id == id)
            .ok_or("No such source.")?;
        let mut private = live.private.clone();
        private.token = Some(value.trim().to_owned()).filter(|token| !token.is_empty());
        store::keep_private(id, &private)?;
        live.private = private;
        (live.due, live.error) = (0, None);
        if live.source.kind == Kind::Ntfy {
            // An open stream goes on with the token it was opened with.
            self.reopen_streams();
        }
        self.changed = true;
        Ok(())
    }

    pub fn remove(&mut self, id: &str) {
        self.sources.retain(|live| live.source.id != id);
        self.keep_sources();
        store::drop_private(id);
        self.log
            .forget(id)
            .iter()
            .for_each(|event| store::drop_event(event));
        self.details.retain(|(source, _)| source != id);
        self.changed = true;
        self.reopen_streams();
    }
}

/// `value` without what is not there, as Luau has it: a key left out.
fn plain(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let there = map.into_iter().filter(|(_, value)| !value.is_null());
            Value::Object(there.map(|(key, value)| (key, plain(value))).collect())
        },
        Value::Array(list) => list.into_iter().map(plain).collect(),
        other => other,
    }
}

/// Text for an address, everything but the plainest characters escaped.
pub(crate) fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
#[path = "engine_tests.rs"]
mod tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
#[path = "apart_tests.rs"]
mod apart_tests;
