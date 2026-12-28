//! Asking whether a stored answer still holds, over any [`Store`].

use {
    crate::{
        Key, Store,
        call::Call,
        flight::{Boarded, Flights, Landed, Lead},
        kept,
    },
    moonframe_http::{
        Error, HeaderMap, HeaderName, Layer, Method, Next, Request, Response, header,
    },
    std::{
        io,
        sync::{
            Mutex, MutexGuard, PoisonError,
            atomic::{AtomicU64, Ordering},
        },
        time::SystemTime,
    },
};

/// Whose answers a request is for: put it in [`Request::extensions`] to have
/// them kept.
#[derive(Clone, Debug)]
pub struct Scope {
    /// The server, by a name that stays its own. [`Cache::forget`] takes the
    /// same.
    pub server: String,
    /// Everything else an answer depends on besides its address: who is signed
    /// in, above all. Never a token itself: a keyed hash of it will do.
    pub revision: String,
    /// [`Cache::generation`] as the request was decided on, which may be well
    /// before a thread makes it: its answer is not stored if anything was
    /// forgotten since.
    pub generation: u64,
    /// Whether the request may change what the server answers to others.
    pub changes: bool,
}

/// Its headers a request is checked by, and those it sends them in.
const CHECKS: [(HeaderName, HeaderName); 2] = [
    (header::ETAG, header::IF_NONE_MATCH),
    (header::LAST_MODIFIED, header::IF_MODIFIED_SINCE),
];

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

impl Layer for Cache {
    fn handle(&self, request: Request, next: Next) -> Result<Response, Error> {
        let Some(scope) = request.extensions.get::<Scope>().cloned() else {
            return next.run(request);
        };
        if scope.changes {
            // Before, for reads made while it runs, and after, for those it
            // overtook: none is joined by one asked once it is done.
            self.changed(&scope.server);
            let answer = next.run(request);
            self.changed(&scope.server);
            return answer;
        }
        // One that already asks for part of an answer, or on a condition, is
        // its caller's to understand.
        let own = CHECKS
            .iter()
            .any(|(_, sent)| request.headers.contains_key(sent))
            || request.headers.contains_key(header::RANGE);
        if request.method != Method::GET || own {
            return next.run(request);
        }
        self.get(request, &scope, next)
    }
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

    fn get(&self, mut request: Request, scope: &Scope, next: Next) -> Landed {
        let asked = request.clone();
        let call = call(&asked, scope);
        let key = call.key();
        let lead = match self.flights.board(call.server, &key) {
            Boarded::Join(flight) => return flight.wait(),
            Boarded::Lead(lead) => lead,
        };
        let stored = self.load(call.server, &key).map(|(stored, _)| stored);
        for (from, to) in CHECKS {
            if let Some(value) = stored.as_ref().and_then(|one| one.headers.get(from)) {
                request.headers.insert(to, value.clone());
            }
        }
        let landed = match (next.run(request), stored) {
            (
                Ok(Response {
                    status: 304,
                    headers,
                    ..
                }),
                Some(mut stored),
            ) => {
                let before = stored.headers.clone();
                // It may bring a new tag or date for the same answer, or say
                // that it must not be stored any more.
                for name in headers.keys() {
                    stored.headers.remove(name);
                }
                stored.headers.extend(headers);
                let same = |name: &HeaderName| before.get(name) == stored.headers.get(name);
                if stores(&stored.headers) && CHECKS.iter().all(|(from, _)| same(from)) {
                    self.write(&lead, &call, || self.store.touch(call.server, &key));
                } else {
                    self.keep(&lead, &call, &key, &stored);
                }
                Ok(stored)
            },
            (Ok(Response { status: 304, .. }), None) => Err(Error::Refused(
                "it said nothing changed, of an answer it was not asked about".to_owned(),
            )),
            (landed, _) => landed.inspect(|answer| self.keep(&lead, &call, &key, answer)),
        };
        lead.land(landed)
    }

    /// What is stored for `request`, which has a [`Scope`], and when the server
    /// last said that it holds.
    pub fn stored(&self, request: &Request) -> Option<(Response, SystemTime)> {
        let scope = request.extensions.get::<Scope>()?;
        if request.method != Method::GET {
            return None;
        }
        let call = call(request, scope);
        self.load(call.server, &call.key())
    }

    /// For a [`Scope`] decided on now.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Something may just have changed at `server`: answers on their way may
    /// be from before, so nobody joins them from here on, and they are not
    /// stored. What is stored stays, as it is checked each time.
    fn changed(&self, server: &str) {
        self.flights.forget(server);
    }

    /// Drops what `server` answered, also what it is about to: for one that
    /// was signed out of.
    pub fn forget(&self, server: &str) -> io::Result<()> {
        let _held = self.hold();
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.flights.forget(server);
        self.store.forget(server)
    }

    /// Drops everything.
    pub fn clear(&self) -> io::Result<()> {
        let _held = self.hold();
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.flights.clear();
        self.store.clear()
    }

    fn hold(&self) -> MutexGuard<'_, ()> {
        self.writes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn load(&self, server: &str, key: &Key) -> Option<(Response, SystemTime)> {
        // One too old or broken is removed: not the one written in its place.
        let _held = self.hold();
        let found = self
            .store
            .load(server, key)
            .inspect_err(|error| tracing::debug!("http cache: cannot read an answer: {error}"))
            .ok()??;
        let Some(response) = kept::read(&found.bytes) else {
            warn("drop", self.store.remove(server, key));
            return None;
        };
        Some((response, found.checked))
    }

    fn keep(&self, lead: &Lead, call: &Call, key: &Key, answer: &Response) {
        let checked = CHECKS
            .iter()
            .any(|(from, _)| answer.headers.contains_key(from));
        match answer.status {
            200 if checked && stores(&answer.headers) => self.write(lead, call, || {
                self.store.save(call.server, key, &kept::write(answer)?)
            }),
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
        let _held = self.hold();
        if call.generation == self.generation() && lead.listed() {
            warn("write", write());
        }
    }
}

fn call<'a>(request: &'a Request, scope: &'a Scope) -> Call<'a> {
    Call {
        server: &scope.server,
        revision: &scope.revision,
        accept: request
            .headers
            .get(header::ACCEPT)
            .and_then(|accept| accept.to_str().ok())
            .unwrap_or_default(),
        address: &request.url,
        generation: scope.generation,
    }
}

fn stores(headers: &HeaderMap) -> bool {
    !headers
        .get_all(header::CACHE_CONTROL)
        .iter()
        .filter_map(|control| control.to_str().ok())
        .any(|control| control.to_ascii_lowercase().contains("no-store"))
}

/// A cache that cannot write costs time, not answers.
fn warn(what: &str, done: io::Result<()>) {
    if let Err(error) = done {
        tracing::warn!("http cache: cannot {what} an answer: {error}");
    }
}
