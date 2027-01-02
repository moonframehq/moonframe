//! Reading the services back, one request at a time. A source's place moves on
//! only once all since the last one was read and kept, so a crash, a lost
//! network or a sleep midway means reading it again, never skipping it.

use {
    crate::{
        engine::{Engine, Live},
        event::{State, kept_as},
        kinds,
        signed::SignedIn,
        source::{Ask, Kind, Since},
        store,
    },
    moonframe_provider::host_call,
    serde_json::{Value, json},
};

/// What is read before the last place: a service may write late.
const AGAIN: u64 = 600;
/// How far back a source's first reading goes.
const FIRST: u64 = 24 * 3600;
/// The most a reading may take before it is begun again.
const LONGEST: u64 = 600;
/// How long a service that says "too much" is left alone.
const BUSY: u64 = 900;

pub struct Pulling {
    source: String,
    step: String,
    started: u64,
    from: u64,
    chase: Vec<String>,
    /// The request under way, of [`Engine::rounds`].
    round: u64,
    cut: bool,
}

/// GitHub's own address, which the user's sign-in goes to.
const GITHUB: &str = "https://api.github.com";

fn send(ask: &Ask, live: &Live, github: Option<&dyn SignedIn>, tag: &str) -> Result<(), String> {
    if let (Some(github), Some(path)) = (github, ask.url.strip_prefix(GITHUB)) {
        return github.read(path, tag);
    }
    let mut headers = json!({ "Accept": "application/json", "User-Agent": "console" });
    if let Some(token) = live.private.token.as_ref().filter(|_| ask.signed) {
        headers["Authorization"] = json!(format!("Bearer {token}"));
    }
    let sent: Result<Value, String> = host_call(
        "http",
        "send",
        &json!({ "url": ask.url, "headers": headers, "tag": tag }),
    );
    sent.map(drop)
}

/// Who asks GitHub: the account the user is signed in to, if they are.
fn github(signed: bool, account: &dyn SignedIn) -> Option<&dyn SignedIn> {
    signed.then_some(account)
}

/// An answer's JSON: as text from the host's `http`, read from an account.
fn body(told: &Value) -> Value {
    match &told["body"] {
        Value::String(text) => serde_json::from_str(text).unwrap_or(Value::Null),
        body => body.clone(),
    }
}

/// Why an answer is none, in words for the user.
fn refused(kind: Kind, told: &Value) -> Option<(String, bool)> {
    let name = format!("{kind:?}").replace("Github", "GitHub");
    if let Some(error) = told["error"].as_str() {
        return Some((format!("{name} could not be read: {error}"), false));
    }
    match told["status"].as_u64() {
        Some(200) => None,
        Some(401) => Some((format!("{name} refused the token."), false)),
        Some(403 | 429) => Some((
            format!(
                "{name} refuses for now: too many requests, or a token that may not read this."
            ),
            true,
        )),
        Some(404) => Some((
            if kind == Kind::Github {
                "GitHub found nothing there. A private repository needs your GitHub account: sign in to it here, in Connections.".to_owned()
            } else {
                format!("{name} found nothing there.")
            },
            false,
        )),
        status => Some((format!("{name} answered {}.", status.unwrap_or(0)), false)),
    }
}

impl Engine {
    /// Whether the source's service can be read back at all.
    pub(crate) fn reads(&self, live: &Live) -> bool {
        match live.source.kind {
            Kind::Github => true,
            Kind::Grafana => live.private.token.is_some() && live.source.base.is_some(),
            Kind::Cloudflare => live.private.token.is_some() && live.source.account.is_some(),
            Kind::Ntfy | Kind::Webhook => false,
        }
    }

    pub(crate) fn read_back(&mut self, now: u64) {
        if let Some(pulling) = &self.pulling {
            if now.saturating_sub(pulling.started) < LONGEST {
                return;
            }
            self.pulling = None;
        }
        if self.ask_details() {
            return;
        }
        let Some(index) = self
            .sources
            .iter()
            .position(|live| live.due <= now && self.reads(live))
        else {
            return;
        };
        let live = &self.sources[index];
        let place = if live.source.caught_up == 0 {
            live.source.added.saturating_sub(FIRST)
        } else {
            live.source.caught_up.saturating_sub(AGAIN)
        };
        let pulling = Pulling {
            source: live.source.id.clone(),
            step: String::new(),
            started: now,
            from: place,
            chase: self.chase(live, now),
            round: 0,
            cut: false,
        };
        let since = Since {
            source: &live.source,
            from: pulling.from,
            now,
            signed: self.signs(live),
            chase: pulling.chase.clone(),
        };
        let ask = kinds::ask(&since, &live.private);
        self.pulling = Some(pulling);
        self.next(ask, now);
    }

    /// The runs GitHub's list may no longer show on its first page: begun and
    /// not ended, or failed and maybe run again since.
    fn chase(&self, live: &Live, now: u64) -> Vec<String> {
        if live.source.kind != Kind::Github {
            return Vec::new();
        }
        let (begun, failed) = if self.signs(live) {
            (20, 5)
        } else {
            (3, 1)
        };
        let recent = |at: u64| at + 24 * 3600 > now;
        let runs = self
            .log
            .of(&live.source.id, State::Run)
            .into_iter()
            .filter(|one| recent(one.at));
        let standing = self.log.standing(now).into_iter();
        let stands = standing.filter(|one| one.source == live.source.id && recent(one.at));
        runs.take(begun)
            .chain(stands.take(failed))
            .filter_map(kinds::github::address)
            .collect()
    }

    /// Sends a reading's next request, or ends it.
    fn next(&mut self, ask: Option<Ask>, now: u64) {
        let Some(pulling) = &self.pulling else {
            return;
        };
        let Some(index) = self
            .sources
            .iter()
            .position(|live| live.source.id == pulling.source)
        else {
            self.pulling = None;
            return;
        };
        let pushed = self.connected(&self.sources[index]) && self.sources[index].source.heard > 0;
        let signed = self.signs(&self.sources[index]);
        let (Some(pulling), live) = (&mut self.pulling, &mut self.sources[index]) else {
            return;
        };
        let Some(ask) = ask else {
            live.source.caught_up = pulling.started;
            live.due = now + kinds::every(live.source.kind, signed, pushed);
            live.error = None;
            live.gap = pulling.cut.then_some((pulling.from, pulling.started));
            self.pulling = None;
            self.changed = true;
            self.keep_sources();
            return;
        };
        self.rounds += 1;
        let github = github(signed, &*self.github);
        pulling.round = self.rounds;
        pulling.step.clone_from(&ask.step);
        if let Err(error) = send(&ask, live, github, &format!("pull:{}", pulling.round)) {
            (live.error, live.due) = (Some(error), now + 60);
            self.pulling = None;
            self.changed = true;
        }
    }

    pub(crate) fn read(&mut self, tag: &str, told: &Value, now: u64) {
        if let Some(id) = tag.strip_prefix("jobs:") {
            self.detailed(id, told);
            return;
        }
        let round = tag
            .strip_prefix("pull:")
            .and_then(|round| round.parse::<u64>().ok());
        let Some(pulling) = self
            .pulling
            .as_mut()
            .filter(|pulling| Some(pulling.round) == round)
        else {
            return;
        };
        let signed_in = self.signed;
        let Some(live) = self
            .sources
            .iter_mut()
            .find(|live| live.source.id == pulling.source)
        else {
            self.pulling = None;
            return;
        };
        let signed = match live.source.kind {
            Kind::Github => signed_in,
            _ => live.private.token.is_some(),
        };
        let asked_one = pulling.step.starts_with("run/") && told["status"] == 404;
        if let Some((error, busy)) = refused(live.source.kind, told).filter(|_| !asked_one) {
            (live.error, live.due) = (
                Some(error),
                now + if busy {
                    BUSY
                } else {
                    120
                },
            );
            self.pulling = None;
            self.changed = true;
            return;
        }
        let body = body(told);
        let (source, started) = (live.source.clone(), pulling.started);
        let since = Since {
            source: &source,
            from: pulling.from,
            now: started,
            signed,
            chase: pulling.chase.clone(),
        };
        let done = kinds::pulled(&since, &pulling.step, &body);
        let out = match done {
            Ok(out) => out,
            Err(error) => {
                (live.error, live.due) = (Some(error), now + 300);
                self.pulling = None;
                self.changed = true;
                return;
            },
        };
        pulling.cut |= out.cut;
        for id in &out.gone {
            let id = kept_as(&source.id, id);
            if self.log.remove(&id) {
                store::drop_event(&id);
                self.changed = true;
            }
        }
        if let Err(error) = self.take(&source.id, out.events, now) {
            self.fail(
                &source.id,
                format!("What was read could not be kept: {error}"),
                now,
            );
            return;
        }
        if let Some(active) = &out.active {
            for id in self.log.settle(&source.id, active, started) {
                self.changed = true;
                let kept = self.log.get(&id).map_or(Ok(()), store::keep);
                if let Err(error) = kept {
                    self.fail(&source.id, error, now);
                    return;
                }
            }
        }
        self.next(out.next, now);
    }

    fn fail(&mut self, source: &str, error: String, now: u64) {
        if let Some(live) = self
            .sources
            .iter_mut()
            .find(|live| live.source.id == source)
        {
            (live.error, live.due) = (Some(error), now + 120);
        }
        self.pulling = None;
        self.changed = true;
    }

    /// Asks which jobs of a failed run failed: no webhook of a run says.
    fn ask_details(&mut self) -> bool {
        let Some((source, id)) = self.details.pop_front() else {
            return false;
        };
        let live = self.sources.iter().find(|live| live.source.id == source);
        let url = self.log.get(&id).and_then(kinds::github::address);
        let (Some(live), Some(url)) = (live, url) else {
            return false;
        };
        let ask = Ask {
            step: String::new(),
            url: format!("{url}/jobs?per_page=50"),
            signed: true,
        };
        let github = github(self.signed, &*self.github);
        send(&ask, live, github, &format!("jobs:{id}")).is_ok()
    }

    fn detailed(&mut self, id: &str, told: &Value) {
        let body = body(told);
        let (Some(names), Some(event)) = (kinds::github::failed(&body), self.log.get(id)) else {
            return;
        };
        let how = event.text.split(" · ").next().unwrap_or("").to_owned();
        if self.log.tell(id, format!("{how} · {names}")) {
            self.changed = true;
            // Left without it, the line only says less.
            if let Some(Err(error)) = self.log.get(id).map(store::keep) {
                moonframe_provider::log(&format!("a run's jobs are not kept: {error}"));
            }
        }
    }
}
