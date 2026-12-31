//! What each message does, and what the followers here are to be told: all but
//! the thread it runs on ([`crate::provider`]).

use {
    crate::{
        Event, announce,
        store::{Next, Publisher, Store},
    },
    moonframe_core::chat_window,
    moonframe_providers::{Origin, from_json, owner},
    serde_json::{Value, json},
    std::collections::BTreeMap,
};

/// Bytes of an event's data, as JSON.
pub(crate) const MAX_DATA: usize = 64 * 1024;
/// Bytes of a key, and of a stream's own name.
const MAX_KEY: usize = 128;
const MAX_NAME: usize = 64;
/// Events a mod may publish at once, and how many more each second.
pub(crate) const BURST: i64 = 100;
const PER_SECOND: i64 = 5;
/// The same for all the mods of a plugin together: each event is written to
/// the disk before it is answered.
pub(crate) const THEIR_BURST: i64 = 200;
const THEIR_PER_SECOND: i64 = 10;

/// A message for a mod.
#[derive(Debug, PartialEq)]
pub(crate) struct Out {
    pub(crate) origin: Origin,
    pub(crate) to: String,
    pub(crate) message: Value,
    /// The package whose mod alone is to hear it, or none (empty) for one of
    /// the app's or the user's own; `None` for an answer, which whoever asked
    /// hears.
    pub(crate) package: Option<String>,
}

impl Out {
    /// What the app is given: with a package it hands `msg` only to a mod that
    /// is still that package's, and else says that it is gone.
    pub(crate) fn addressed(self) -> Value {
        match self.package {
            Some(package) => json!({ "package": package, "msg": self.message }),
            None => self.message,
        }
    }
}

/// A follower that is running, in one window or several.
pub(crate) struct Live {
    follower: String,
    /// Its name in the store, which has the package ([`place`]).
    place: String,
    /// That package, or none.
    package: String,
    stream: String,
    /// The windows it runs in. One is told, the first: the others are there
    /// for when that one closes or does not answer.
    origins: Vec<Origin>,
    /// The event told and not acknowledged yet.
    told: Option<i64>,
    /// When to look for what is next for it, in unix seconds; `None` until
    /// its stream has news.
    look: Option<i64>,
}

/// What a mod, or a plugin, may still publish now.
struct Allowance {
    left: i64,
    at: i64,
}

pub(crate) struct Engine {
    store: Store,
    live: Vec<Live>,
    /// By mod, and by package: its name in brackets, as no mod's is.
    rates: BTreeMap<String, Allowance>,
    /// Something was published, or a follower came, went or was done with an
    /// event, since [`Self::take_news`].
    news: bool,
}

impl Engine {
    /// `live` are the followers an engine before this one left running.
    pub(crate) fn new(store: Store, mut live: Vec<Live>) -> Self {
        for one in &mut live {
            one.look = Some(0);
        }
        Self {
            store,
            live,
            rates: BTreeMap::new(),
            news: false,
        }
    }

    pub(crate) fn into_live(self) -> Vec<Live> {
        self.live
    }

    /// Whether something changed since this was last asked, which other copies
    /// of the app are to hear of: they have followers, or show the log.
    pub(crate) fn take_news(&mut self) -> bool {
        std::mem::take(&mut self.news)
    }

    /// Whether a follower runs here, for whom another copy may publish.
    pub(crate) fn has_followers(&self) -> bool {
        !self.live.is_empty()
    }

    /// Another copy of the app may have published: looks for each follower
    /// that waits for news.
    pub(crate) fn look_again(&mut self) {
        for one in &mut self.live {
            one.look.get_or_insert(0);
        }
    }

    /// Does what the mod `from` asks, or notes what the app says (`from` is
    /// empty); the answer, if there is one. `package` is the one the mod is
    /// of, as the app says: none for one of its own or the user's.
    pub(crate) fn heard(
        &mut self,
        from: &str,
        package: Option<&str>,
        origin: Origin,
        message: &Value,
        now: i64,
    ) -> Option<Out> {
        if from.is_empty() {
            self.host(origin, message);
            return None;
        }
        self.replaced(from, package);
        let action = ["publish", "follow", "ack", "unfollow"]
            .into_iter()
            .find(|action| !message[*action].is_null());
        let done = match action {
            Some("publish") => self.publish(from, package, message, now),
            Some("follow") => self.follow(from, package, origin, message, now),
            Some("ack") => self.ack(from, package, message, now),
            Some("unfollow") => self.unfollow(from, package, message),
            _ => Err("the events take `publish`, `follow`, `ack` or `unfollow`".to_owned()),
        };
        // One published again under its key changed nothing.
        self.news |= done.is_ok() && action != Some("publish");
        let id = &message["id"];
        // Only who asks to know hears that it went well: an answer runs the
        // mod's `update` and draws it again.
        if done.is_ok() && id.is_null() {
            return None;
        }
        let mut answer = done.unwrap_or_else(|error| json!({ "error": error }));
        answer["events"] = json!(action);
        answer["ok"] = json!(answer.get("error").is_none());
        if !id.is_null() {
            answer["id"] = id.clone();
        }
        Some(Out {
            origin,
            to: from.to_owned(),
            message: answer,
            package: None,
        })
    }

    /// A window closed, or an event came to a mod that no longer runs.
    fn host(&mut self, origin: Origin, message: &Value) {
        let gone = message["gone"].as_str();
        if gone.is_none() && message["closed"] != true {
            return;
        }
        // Of which package, if another has a mod of that name there now.
        let package = message["package"].as_str();
        let Self { live, store, .. } = self;
        live.retain_mut(|one| {
            if gone.is_some_and(|gone| gone != one.follower)
                || package.is_some_and(|package| package != one.package)
            {
                return true;
            }
            let first = one.origins.first() == Some(&origin);
            one.origins.retain(|known| *known != origin);
            if first && let Some(seq) = one.told.take() {
                if let Err(problem) = store.unheard(&one.place, &one.stream, seq) {
                    tracing::warn!("{problem}");
                }
                one.look = Some(0);
            }
            !one.origins.is_empty()
        });
    }

    fn publish(
        &mut self,
        from: &str,
        package: Option<&str>,
        message: &Value,
        now: i64,
    ) -> Result<Value, String> {
        let owner = publisher(from)?;
        let name = message["publish"].as_str().unwrap_or_default();
        if !plain(name, MAX_NAME) {
            return Err(format!(
                "a stream's name is 1 to {MAX_NAME} of a-z, A-Z, 0-9, - _ .; it is published \
                 under your mod's own name, `{owner}/`"
            ));
        }
        let key = match &message["key"] {
            Value::Null => None,
            Value::String(key) if !key.is_empty() && key.len() <= MAX_KEY => Some(key.as_str()),
            _ => return Err(format!("a key is text of 1 to {MAX_KEY} bytes")),
        };
        let data = &message["data"];
        let text = data.to_string();
        if text.len() > MAX_DATA {
            return Err(format!(
                "an event holds {MAX_DATA} bytes at most; this one has {}",
                text.len()
            ));
        }
        let stream = format!("{owner}/{name}");
        // What can't be told to a follower must not be kept for one: checked
        // as it is told at its largest.
        let mut event = Event {
            stream,
            seq: i64::MAX,
            by: owner.to_owned(),
            at: now,
            data: data.clone(),
        };
        let largest = Out {
            origin: None.into(),
            to: String::new(),
            message: telling(&event, 1, 1, 1),
            package: Some(String::new()),
        };
        from_json(&largest.addressed()).map_err(|error| error.to_string())?;
        self.allow(owner, package, now)?;
        let by = Publisher {
            owner,
            package: package.unwrap_or_default(),
        };
        let published = (self.store).publish(by, &event.stream, &text, key, now)?;
        if !published.again {
            for one in (self.live.iter_mut()).filter(|one| one.stream == event.stream) {
                one.look.get_or_insert(0);
            }
            self.news = true;
            event.seq = published.seq;
            announce(&event);
        }
        let mut answer = json!({ "seq": published.seq });
        if published.again {
            answer["again"] = json!(true);
        }
        Ok(answer)
    }

    fn follow(
        &mut self,
        from: &str,
        package: Option<&str>,
        origin: Origin,
        message: &Value,
        now: i64,
    ) -> Result<Value, String> {
        let stream = stream(&message["follow"])?;
        let start = match &message["from"] {
            Value::Null => false,
            Value::String(at) if at == "now" => false,
            Value::String(at) if at == "start" => true,
            _ => return Err("`from` is \"now\" or \"start\"".to_owned()),
        };
        let (named, owner) = (place(from, package), place(module(from), package));
        let at = (self.live.iter()).position(|one| one.place == named && one.stream == stream);
        let kept = (self.store).follow(&named, &owner, stream, start, at.is_none(), now)?;
        let at = at.unwrap_or_else(|| {
            self.live.push(Live {
                follower: from.to_owned(),
                place: named,
                package: package.unwrap_or_default().to_owned(),
                stream: stream.to_owned(),
                origins: Vec::new(),
                told: None,
                look: None,
            });
            self.live.len() - 1
        });
        if let Some(one) = self.live.get_mut(at) {
            if !one.origins.contains(&origin) {
                one.origins.push(origin);
            }
            one.look = Some(0);
        }
        Ok(json!({ "stream": stream, "seq": kept.seen, "aside": kept.aside }))
    }

    fn ack(
        &mut self,
        from: &str,
        package: Option<&str>,
        message: &Value,
        now: i64,
    ) -> Result<Value, String> {
        let from = place(from, package);
        let stream = stream(&message["ack"])?;
        let seq = message["seq"]
            .as_i64()
            .ok_or("`ack` takes `seq`, the event's number")?;
        self.store.ack(&from, stream, seq)?;
        for one in (self.live.iter_mut())
            .filter(|one| one.place == from && one.stream == stream)
            .filter(|one| one.told.is_some_and(|told| told <= seq))
        {
            one.told = None;
            one.look = Some(now);
        }
        Ok(json!({ "stream": stream, "seq": seq }))
    }

    fn unfollow(
        &mut self,
        from: &str,
        package: Option<&str>,
        message: &Value,
    ) -> Result<Value, String> {
        let from = place(from, package);
        let stream = stream(&message["unfollow"])?;
        self.live
            .retain(|one| one.place != from || one.stream != stream);
        self.store.unfollow(&from, stream)?;
        Ok(json!({ "stream": stream }))
    }

    /// Takes one from what `owner`, and the plugin it is of, may publish now.
    fn allow(&mut self, owner: &str, package: Option<&str>, now: i64) -> Result<(), String> {
        let own = (owner.to_owned(), BURST, PER_SECOND, "a mod publishes");
        let theirs = package.map(|package| {
            let says = "the mods of a plugin together publish";
            let whose = format!("({package})");
            (whose, THEIR_BURST, THEIR_PER_SECOND, says)
        });
        let all: Vec<_> = std::iter::once(own).chain(theirs).collect();
        for (whose, burst, per_second, says) in &all {
            let rate = (self.rates.entry(whose.clone())).or_insert(Allowance {
                left: *burst,
                at: now,
            });
            let since = (now - rate.at).max(0);
            rate.left = (since.saturating_mul(*per_second))
                .saturating_add(rate.left)
                .min(*burst);
            rate.at = now;
            if rate.left == 0 {
                return Err(format!(
                    "too many events at once: {says} {per_second} a second, and up to {burst} \
                     in a burst"
                ));
            }
        }
        // Only what goes on is counted, for either.
        for (whose, ..) in &all {
            if let Some(rate) = self.rates.get_mut(whose) {
                rate.left -= 1;
            }
        }
        Ok(())
    }

    /// Drops what a package that had the mod's name here before `package`
    /// followed: its events are not told to this one.
    fn replaced(&mut self, from: &str, package: Option<&str>) {
        let name = module(from);
        self.live.retain(|one| {
            module(&one.follower) != name || one.place == place(&one.follower, package)
        });
    }

    /// What the followers are to be told at `now`, and when to look again.
    pub(crate) fn due(&mut self, now: i64) -> (Vec<Out>, Option<i64>) {
        let mut news = Vec::new();
        let Self { live, store, .. } = self;
        for one in live.iter_mut() {
            while one.look.is_some_and(|look| look <= now) {
                match store.next(&one.place, &one.stream, now) {
                    Ok(next) => one.hear(next, now, &mut news),
                    Err(problem) => {
                        tracing::warn!("{problem}");
                        one.look = Some(now + 60);
                    },
                }
            }
        }
        (news, live.iter().filter_map(|one| one.look).min())
    }
}

impl Live {
    fn hear(&mut self, next: Next, now: i64, news: &mut Vec<Out>) {
        let message = match next {
            Next::Nothing => {
                self.look = None;
                return;
            },
            Next::Wait(due) => {
                self.look = Some(due.max(now + 1));
                return;
            },
            // The next event is looked for at once.
            Next::Aside { seq, aside } => {
                self.told = None;
                json!({ "events": "aside", "stream": self.stream, "seq": seq, "aside": aside })
            },
            Next::Tell {
                event,
                attempt,
                missed,
                aside,
                due,
            } => {
                // It did not answer there: another window may.
                if self.told == Some(event.seq) {
                    self.origins.rotate_left(1);
                }
                self.told = Some(event.seq);
                self.look = Some(due);
                telling(&event, attempt, missed, aside)
            },
        };
        let Some(origin) = self.origins.first() else {
            return;
        };
        news.push(Out {
            origin: *origin,
            to: self.follower.clone(),
            message,
            package: Some(self.package.clone()),
        });
    }
}

/// The message that tells a follower of `event`.
fn telling(event: &Event, attempt: i64, missed: i64, aside: i64) -> Value {
    let mut told = json!({
        "stream": event.stream,
        "seq": event.seq,
        "by": event.by,
        "at": event.at,
        "data": event.data,
        "attempt": attempt,
    });
    for (name, count) in [("missed", missed), ("aside", aside)] {
        if count > 0 {
            told[name] = json!(count);
        }
    }
    json!({ "event": told })
}

/// The mod whose streams the sender `from` publishes: itself, or the one that
/// drew it. A copy of a mod (`weather#2`) may be mounted by any other, with
/// props of its choosing, so it does not speak for the mod; a chat's window
/// (`window-3#shown`) is mounted by the shell only. What is tried in a scratch
/// window keeps nothing.
fn publisher(from: &str) -> Result<&str, String> {
    let owner = owner(from);
    let name = module(from);
    if name.starts_with("scratch:") || name.starts_with("demo:") {
        return Err("a mod tried in a window of its own publishes no events".to_owned());
    }
    if owner != name && !chat_window(name) {
        return Err(format!(
            "`{owner}` is a copy of `{name}`: only the mod itself publishes its events"
        ));
    }
    Ok(name)
}

/// What the store calls the follower `from` of `package`. Two packages may have
/// a mod of one name, one in each copy of the app, and each has places of its
/// own. No mod's name has a space.
fn place(from: &str, package: Option<&str>) -> String {
    match package {
        Some(package) => format!("{from} ({package})"),
        None => from.to_owned(),
    }
}

/// The mod `from` is, is a copy of, or is drawn by.
fn module(from: &str) -> &str {
    from.split(['#', '/']).next().unwrap_or(from)
}

fn plain(name: &str, longest: usize) -> bool {
    !name.is_empty()
        && name.len() <= longest
        && (name.bytes()).all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

/// A stream's whole name, `<mod>/<name>`.
fn stream(name: &Value) -> Result<&str, String> {
    let name = name.as_str().unwrap_or_default();
    let whole = name.split_once('/').is_some_and(|(owner, own)| {
        // An entry a host added has a name of two parts: `acme:notes`.
        owner.len() <= 2 * MAX_NAME
            && owner.split(':').all(|part| plain(part, MAX_NAME))
            && plain(own, MAX_NAME)
    });
    if !whole {
        return Err("a stream is `<mod>/<name>`, such as `weather/reading`".to_owned());
    }
    Ok(name)
}

#[cfg(test)]
#[path = "engine/tests.rs"]
mod tests;
