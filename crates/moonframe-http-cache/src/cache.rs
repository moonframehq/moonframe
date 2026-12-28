//! Asking whether a stored answer still holds, over any [`Store`].

use {
    crate::{
        Call, Key, Store,
        flight::{Boarded, Flights, Landed, Lead},
    },
    serde::{Deserialize, Serialize},
    serde_json::Value,
    std::{io, time::SystemTime},
};

/// Of what is kept: another version's is not read.
const VERSION: u32 = 1;

/// What the server said to ask by, exactly as it said it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    /// Its `ETag`, to send as `If-None-Match`.
    pub etag: Option<String>,
    /// Its `Last-Modified`, to send as `If-Modified-Since`.
    pub modified: Option<String>,
}

impl Known {
    pub fn is_empty(&self) -> bool {
        self.etag.is_none() && self.modified.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
    /// Leave it empty for an answer that must not be stored (`Cache-Control:
    /// no-store`).
    pub known: Known,
}

#[derive(Serialize)]
struct Keeps<'a> {
    version: u32,
    reply: &'a Reply,
}

#[derive(Deserialize)]
struct Kept {
    version: u32,
    reply: Reply,
}

pub struct Cache {
    store: Box<dyn Store>,
    flights: Flights,
}

impl Cache {
    pub fn new(store: impl Store + 'static) -> Self {
        Self {
            store: Box::new(store),
            flights: Flights::default(),
        }
    }

    /// The server's answer to `call`. `send` makes the request, with the
    /// headers it is given; when it brings a 304, this is the stored answer
    /// with the status it had.
    ///
    /// Identical calls at once share one `send`, and its failure.
    pub fn get(&self, call: &Call, send: impl FnOnce(&Known) -> Landed) -> Landed {
        let key = call.key();
        let lead = match self.flights.board(call.server, &key) {
            Boarded::Join(flight) => return flight.wait(),
            Boarded::Lead(lead) => lead,
        };
        let stored = self.load(call.server, &key).map(|(reply, _)| reply);
        let known = stored
            .as_ref()
            .map(|reply| reply.known.clone())
            .unwrap_or_default();
        let landed = match (send(&known), stored) {
            (Ok(Reply { status: 304, .. }), Some(stored)) => {
                if lead.listed() {
                    warn("mark", self.store.touch(call.server, &key));
                }
                Ok(stored)
            },
            (Ok(Reply { status: 304, .. }), None) => {
                Err("the service said nothing changed, of an answer it was not asked about".into())
            },
            (landed, _) => landed.inspect(|reply| self.keep(&lead, call.server, &key, reply)),
        };
        lead.land(landed)
    }

    /// What is stored for `call`, and when the server last said that it holds.
    pub fn stored(&self, call: &Call) -> Option<(Reply, SystemTime)> {
        self.load(call.server, &call.key())
    }

    /// Something may just have changed at `server`: answers on their way may
    /// be from before, so nobody joins them from here on, and they are not
    /// stored. What is stored stays, as it is checked each time.
    pub fn changed(&self, server: &str) {
        self.flights.forget(server);
    }

    /// Drops what `server` answered, also what it is about to: for one that
    /// was signed out of.
    pub fn forget(&self, server: &str) -> io::Result<()> {
        // Off the list first: what lands from here on is not stored.
        self.flights.forget(server);
        self.store.forget(server)
    }

    /// Drops everything.
    pub fn clear(&self) -> io::Result<()> {
        self.flights.clear();
        self.store.clear()
    }

    fn load(&self, server: &str, key: &Key) -> Option<(Reply, SystemTime)> {
        let found = self
            .store
            .load(server, key)
            .inspect_err(|error| tracing::debug!("http cache: cannot read an answer: {error}"))
            .ok()??;
        let kept = serde_json::from_slice::<Kept>(&found.bytes)
            .ok()
            .filter(|kept| kept.version == VERSION);
        let Some(kept) = kept else {
            warn("drop", self.store.remove(server, key));
            return None;
        };
        Some((kept.reply, found.checked))
    }

    fn keep(&self, lead: &Lead, server: &str, key: &Key, reply: &Reply) {
        if !lead.listed() {
            return;
        }
        match reply.status {
            200 if !reply.known.is_empty() => {
                let keeps = Keeps {
                    version: VERSION,
                    reply,
                };
                let saved = serde_json::to_vec(&keeps)
                    .map_err(io::Error::from)
                    .and_then(|bytes| self.store.save(server, key, &bytes));
                warn("keep", saved);
            },
            // Not there, or not this user's to see, any more.
            200 | 401 | 403 | 404 | 410 => warn("drop", self.store.remove(server, key)),
            // The service has trouble: what is stored may well still hold.
            _ => return,
        }
        // Dropped while it was being saved: what dropped it may have looked
        // before the answer was there.
        if !lead.listed() {
            warn("drop", self.store.remove(server, key));
        }
    }
}

/// A cache that cannot write costs time, not answers.
fn warn(what: &str, done: io::Result<()>) {
    if let Err(error) = done {
        tracing::warn!("http cache: cannot {what} an answer: {error}");
    }
}
