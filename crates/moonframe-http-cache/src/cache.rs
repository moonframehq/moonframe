//! Asking whether a stored answer still holds, over any [`Store`].

use {
    crate::{
        Call, Key, Store,
        flight::{Boarded, Flights, Landed, Lead},
    },
    serde::{Deserialize, Serialize},
    serde_json::Value,
    std::{
        io,
        sync::{
            Mutex, PoisonError,
            atomic::{AtomicU64, Ordering},
        },
        time::SystemTime,
    },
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
    pub known: Known,
    /// Whether it may be stored: not with `Cache-Control: no-store`.
    #[serde(skip, default = "yes")]
    pub stores: bool,
}

fn yes() -> bool {
    true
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
    /// Counts what was forgotten.
    generation: AtomicU64,
    /// Held while the store is used, from finding that an answer may still go
    /// there until it has: nothing comes in the middle of a write, and none is
    /// of what was found before another.
    writes: Mutex<()>,
}

impl Cache {
    pub fn new(store: impl Store + 'static) -> Self {
        Self {
            store: Box::new(store),
            flights: Flights::default(),
            generation: AtomicU64::new(0),
            writes: Mutex::new(()),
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
            (
                Ok(Reply {
                    status: 304,
                    known,
                    stores,
                    ..
                }),
                Some(mut stored),
            ) => {
                // It may bring a new tag or date for the same answer.
                let before = stored.known.clone();
                stored.known.etag = known.etag.or(stored.known.etag);
                stored.known.modified = known.modified.or(stored.known.modified);
                stored.stores = stores;
                if stores && stored.known == before {
                    self.write(&lead, call, || self.store.touch(call.server, &key));
                } else {
                    self.keep(&lead, call, &key, &stored);
                }
                Ok(stored)
            },
            (Ok(Reply { status: 304, .. }), None) => {
                Err("the service said nothing changed, of an answer it was not asked about".into())
            },
            (landed, _) => landed.inspect(|reply| self.keep(&lead, call, &key, reply)),
        };
        lead.land(landed)
    }

    /// What is stored for `call`, and when the server last said that it holds.
    pub fn stored(&self, call: &Call) -> Option<(Reply, SystemTime)> {
        self.load(call.server, &call.key())
    }

    /// For a [`Call`] decided on now.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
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
        let _held = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.flights.forget(server);
        self.store.forget(server)
    }

    /// Drops everything.
    pub fn clear(&self) -> io::Result<()> {
        let _held = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.flights.clear();
        self.store.clear()
    }

    fn load(&self, server: &str, key: &Key) -> Option<(Reply, SystemTime)> {
        // One too old or broken is removed: not the one written in its place.
        let _held = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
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

    fn keep(&self, lead: &Lead, call: &Call, key: &Key, reply: &Reply) {
        match reply.status {
            200 if reply.stores && !reply.known.is_empty() => {
                let keeps = Keeps {
                    version: VERSION,
                    reply,
                };
                self.write(lead, call, || {
                    let bytes = serde_json::to_vec(&keeps)?;
                    self.store.save(call.server, key, &bytes)
                });
            },
            // Not there, or not this user's to see, any more.
            200 | 401 | 403 | 404 | 410 => {
                self.write(lead, call, || self.store.remove(call.server, key));
            },
            // The service has trouble: what is stored may well still hold.
            _ => {},
        }
    }

    /// Runs `write`, unless something changed or was forgotten since `call`
    /// was decided on. What comes to change it meanwhile waits, and has the
    /// last word.
    fn write(&self, lead: &Lead, call: &Call, write: impl FnOnce() -> io::Result<()>) {
        let _held = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        if call.generation == self.generation() && lead.listed() {
            warn("write", write());
        }
    }
}

/// A cache that cannot write costs time, not answers.
fn warn(what: &str, done: io::Result<()>) {
    if let Err(error) = done {
        tracing::warn!("http cache: cannot {what} an answer: {error}");
    }
}
