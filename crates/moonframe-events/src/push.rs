//! Hearing of things as they happen: a stream from each ntfy server, and the
//! relay's socket. Whatever breaks is opened again, and the services are read
//! back for what came meanwhile.

use {
    crate::{
        engine::Engine,
        event::{Event, State},
        kinds,
        relay::{self, Delivery},
        source::{Kind, Source, Via},
        store,
    },
    moonframe_provider::host_call,
    serde_json::{Value, json},
    std::collections::BTreeSet,
};

/// ntfy says something at least every 45 seconds: after this it is gone.
const SILENT: u64 = 150;
/// How long ntfy.sh keeps a message, and about how long a server of the
/// user's own or a paid account does.
const KEPT: u64 = 12 * 3600;
const KEPT_LONG: u64 = 5 * 24 * 3600;
/// How long pushes were known to get here is written this often.
const WRITTEN: u64 = 600;

#[derive(Default)]
pub struct Stream {
    id: Option<u64>,
    /// The server has taken it.
    open: bool,
    told: u64,
    retry: u64,
    failed: u32,
    pub error: Option<String>,
}

impl Stream {
    /// It ended. One that was open does now and then: that is no error yet.
    fn lost(&mut self, now: u64, error: Option<String>) {
        let was_open = std::mem::take(&mut self.open);
        self.id = None;
        self.failed = if was_open {
            0
        } else {
            self.failed.saturating_add(1)
        };
        self.retry = now + 2_u64.saturating_pow(self.failed.min(8));
        self.error = error.filter(|_| !was_open);
    }
}

fn span(seconds: u64) -> String {
    match seconds / 3600 {
        0 => format!("{} min", seconds / 60),
        hours @ 1..48 => format!("{hours} h"),
        hours => format!("{} days", hours / 24),
    }
}

impl Engine {
    pub(crate) fn connected(&self, source: &Source) -> bool {
        match source.via {
            Via::Ntfy => self
                .streams
                .get(&source.server)
                .is_some_and(|stream| stream.open),
            Via::Relay => self.relay.ready,
        }
    }

    pub(crate) fn connect(&mut self, now: u64) {
        let on_relay = self
            .sources
            .iter()
            .any(|live| live.source.via == Via::Relay);
        if on_relay {
            self.changed |= self.relay.listen(now);
        } else {
            self.relay.drop_all();
        }
        if self.relay.missed() {
            let of_it = self
                .sources
                .iter_mut()
                .filter(|live| live.source.via == Via::Relay);
            of_it.for_each(|live| live.due = live.due.min(now + 30));
        }
        let servers: BTreeSet<String> = self
            .sources
            .iter()
            .filter(|live| live.source.via == Via::Ntfy)
            .map(|live| live.source.server.clone())
            .collect();
        for server in servers {
            self.stream(&server, now);
        }
        for at in 0..self.sources.len() {
            if self.connected(&self.sources[at].source) {
                self.sources[at].source.alive = now;
            }
        }
        if !self.sources.is_empty() && now.saturating_sub(self.kept) >= WRITTEN {
            self.keep_sources();
        }
    }

    /// Opens the stream of a server's topics, from a little before the last
    /// message heard: one heard twice changes nothing.
    fn stream(&mut self, server: &str, now: u64) {
        let topics: Vec<(&str, u64)> = self
            .sources
            .iter()
            .filter(|live| live.source.via == Via::Ntfy && live.source.server == server)
            .filter(|live| !live.private.topic.is_empty())
            .map(|live| {
                (
                    live.private.topic.as_str(),
                    live.source.heard.max(live.source.added),
                )
            })
            .collect();
        let names: Vec<&str> = topics.iter().map(|(name, _)| *name).collect();
        let from = topics
            .iter()
            .map(|(_, at)| *at)
            .min()
            .unwrap_or(now)
            .saturating_sub(300);
        let url = format!("https://{server}/{}/json?since={from}", names.join(","));
        if names.is_empty() {
            return;
        }
        // An account's token, for a server or a topic that is not open to all.
        let of_it = |live: &&crate::engine::Live| {
            live.source.kind == Kind::Ntfy && live.source.server == server
        };
        let token = self
            .sources
            .iter()
            .filter(of_it)
            .find_map(|live| live.private.token.as_ref());
        let headers = token.map_or_else(
            || json!({}),
            |token| json!({ "Authorization": format!("Bearer {token}") }),
        );
        let stream = self.streams.entry(server.to_owned()).or_default();
        if let Some(id) = stream.id {
            if now.saturating_sub(stream.told) <= SILENT {
                return;
            }
            relay::cancel(id);
            stream.lost(now, None);
        }
        if now < stream.retry {
            return;
        }
        let asked = json!({ "url": url, "format": "lines", "timeout": 3600, "headers": headers, "tag": format!("ntfy:{server}") });
        let sent: Result<Value, String> = host_call("http", "stream", &asked);
        match sent {
            Ok(sent) => (stream.id, stream.told) = (sent["id"].as_u64(), now),
            Err(error) => stream.lost(now, Some(error)),
        }
        self.changed = true;
    }

    /// Ends the streams, to open them with the topics there are now.
    pub(crate) fn reopen_streams(&mut self) {
        let ids = self.streams.values().filter_map(|stream| stream.id);
        ids.for_each(relay::cancel);
        self.streams.clear();
    }

    pub(crate) fn woke(&mut self, now: u64) {
        self.reopen_streams();
        self.relay.drop_all();
        self.pulling = None;
        for live in &mut self.sources {
            (live.due, live.error) = (now, None);
        }
        self.changed = true;
    }

    /// An answer of the host's `http`, by what it was asked for.
    pub(crate) fn answered(&mut self, told: &Value, now: u64) {
        let tag = told["tag"].as_str().unwrap_or("").to_owned();
        if let Some(server) = tag.strip_prefix("ntfy:") {
            self.streamed(server, told, now);
        } else if matches!(tag.as_str(), "relay" | "hook") {
            let ready = self.relay.ready;
            match self.relay.heard(&tag, told, now) {
                relay::Heard::Nothing => {},
                relay::Heard::Ready => self.caught(Via::Relay, None, now),
                relay::Heard::Delivery(socket, delivery) => {
                    let status = self.delivered(&delivery, now);
                    self.relay.answer(socket, status);
                },
            }
            self.changed |= ready != self.relay.ready;
        } else {
            self.read(&tag, told, now);
        }
    }

    /// Pushes get here again: whatever came while they did not is asked for,
    /// and where nobody kept it, the user is told from when to when.
    fn caught(&mut self, via: Via, server: Option<&str>, now: u64) {
        let mut gaps = Vec::new();
        let reads: Vec<bool> = self.sources.iter().map(|live| self.reads(live)).collect();
        for (live, reads) in self.sources.iter_mut().zip(reads) {
            if live.source.via != via || server.is_some_and(|server| server != live.source.server) {
                continue;
            }
            live.due = live.due.min(now);
            // What is written of the last time is up to WRITTEN old.
            let usual = live.source.server == crate::source::ntfy() && live.private.token.is_none();
            let lost = match (via, usual) {
                (Via::Relay, _) => WRITTEN + SILENT,
                (Via::Ntfy, true) => KEPT,
                (Via::Ntfy, false) => KEPT_LONG,
            };
            let since = live.source.alive;
            if !reads && since > 0 && now.saturating_sub(since) > lost {
                // ntfy still had its last hours.
                let to = if via == Via::Relay {
                    now
                } else {
                    now - lost
                };
                live.gap = Some((since, to));
                let mut told = Event::new(format!("gap:{since}"), to, State::Info, "console/gap");
                live.source.title.clone_into(&mut told.title);
                told.text = format!(
                    "nothing was heard for {}, and nobody kept what came",
                    span(to - since)
                );
                gaps.push((live.source.id.clone(), told));
            }
        }
        for (source, told) in gaps {
            if let Err(error) = self.take(&source, vec![told], now) {
                self.error = Some(error);
            }
        }
        self.changed = true;
    }

    fn streamed(&mut self, server: &str, told: &Value, now: u64) {
        let Some(stream) = self.streams.get_mut(server) else {
            return;
        };
        if stream.id != told["id"].as_u64() {
            return;
        }
        stream.told = now;
        let status = told["status"].as_u64();
        let error = told["error"].as_str().map(str::to_owned);
        if error.is_some() || told["done"] == true {
            let why = status.filter(|status| *status != 200);
            let error = error.or_else(|| {
                why.map(|status| match status {
                    429 => format!("{server} says it is asked too much."),
                    status => format!("{server} answered {status}."),
                })
            });
            stream.lost(now, error);
            self.changed = true;
            return;
        }
        let message: Value = told["data"]
            .as_str()
            .and_then(|data| serde_json::from_str(data).ok())
            .unwrap_or(Value::Null);
        match message["event"].as_str() {
            Some("open") => {
                (stream.open, stream.failed, stream.error) = (true, 0, None);
                self.caught(Via::Ntfy, Some(server), now);
            },
            Some("message") => self.message(server, &message, now),
            _ => {},
        }
    }

    fn message(&mut self, server: &str, message: &Value, now: u64) {
        let (topic, at) = (
            message["topic"].as_str().unwrap_or(""),
            message["time"].as_u64().unwrap_or(now),
        );
        let found = self.sources.iter().position(|live| {
            live.source.via == Via::Ntfy
                && live.source.server == server
                && live.private.topic == topic
        });
        let Some(index) = found else {
            return;
        };
        let source = self.sources[index].source.clone();
        let (events, more) = kinds::message(source.kind, message);
        if let Err(error) = self.take(&source.id, events, now) {
            // Its place stays before this message, which is asked for again.
            self.sources[index].error = Some(format!("What came could not be kept: {error}"));
            self.reopen_streams();
            return;
        }
        let live = &mut self.sources[index];
        if more {
            live.due = now;
        }
        if at > live.source.heard {
            live.source.heard = at;
            self.keep_sources();
        }
        self.changed = true;
    }

    /// Takes in a webhook, and says what its sender is to hear. Only what is
    /// kept is said to have come: GitHub shows the others as failed.
    pub(crate) fn delivered(&mut self, delivery: &Delivery, now: u64) -> u16 {
        let found = self.sources.iter().position(|live| {
            live.source.via == Via::Relay && crate::keys::same(&delivery.token, &live.private.hook)
        });
        let Some(index) = found else {
            return 404;
        };
        let source = self.sources[index].source.clone();
        let hook = kinds::Hook {
            headers: &delivery.headers,
            body: &delivery.body,
            at: now,
        };
        let events = match kinds::hook(source.kind, &self.sources[index].private, &hook) {
            Ok(events) => events,
            Err(status) => {
                let why = if status == kinds::FORM {
                    "GitHub sends a form: set the webhook's content type to application/json."
                } else {
                    "A webhook came with the wrong secret, and was refused."
                };
                self.sources[index].error = Some(why.to_owned());
                self.changed = true;
                return status;
            },
        };
        if events.is_empty() {
            self.undone(&delivery.body);
        }
        if let Err(error) = self.take(&source.id, events, now) {
            self.sources[index].error = Some(format!("What came could not be kept: {error}"));
            self.changed = true;
            return 503;
        }
        let live = &mut self.sources[index];
        (live.source.heard, live.error) = (now, None);
        self.keep_sources();
        self.changed = true;
        202
    }

    /// Takes out the start of a run that was then skipped or cancelled.
    fn undone(&mut self, body: &[u8]) {
        let body: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        if let Some(id) = kinds::github::undone(&body).filter(|id| self.log.remove(id)) {
            store::drop_event(&id);
        }
    }
}
