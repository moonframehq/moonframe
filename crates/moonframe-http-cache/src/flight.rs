//! Reads on their way, which identical ones wait for instead of asking again.

use {
    crate::Key,
    moonframe_http::{Error, Response},
    std::{
        collections::HashMap,
        sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    },
};

pub(crate) type Landed = Result<Response, Error>;

/// One read on its way.
#[derive(Default)]
pub(crate) struct Flight {
    landed: Mutex<Option<Landed>>,
    told: Condvar,
}

impl Flight {
    fn land(&self, landed: Landed) {
        lock(&self.landed).get_or_insert(landed);
        self.told.notify_all();
    }

    pub(crate) fn wait(&self) -> Landed {
        let mut landed = lock(&self.landed);
        loop {
            if let Some(landed) = landed.as_ref() {
                return landed.clone();
            }
            landed = self
                .told
                .wait(landed)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

struct Listed {
    server: String,
    flight: Arc<Flight>,
}

/// The reads on their way, by key. One that is no longer listed when it lands
/// was asked before something changed: it must not be stored.
#[derive(Default)]
pub(crate) struct Flights(Mutex<HashMap<Key, Listed>>);

pub(crate) enum Boarded<'a> {
    /// This caller asks, for whoever joins.
    Lead(Lead<'a>),
    Join(Arc<Flight>),
}

impl Flights {
    /// Joins the read of `key`, or leads one.
    pub(crate) fn board(&self, server: &str, key: &Key) -> Boarded<'_> {
        let mut flights = lock(&self.0);
        if let Some(listed) = flights.get(key) {
            return Boarded::Join(listed.flight.clone());
        }
        let flight = Arc::new(Flight::default());
        flights.insert(key.clone(), Listed {
            server: server.to_owned(),
            flight: flight.clone(),
        });
        Boarded::Lead(Lead {
            flights: self,
            key: key.clone(),
            flight,
        })
    }

    pub(crate) fn forget(&self, server: &str) {
        lock(&self.0).retain(|_, listed| listed.server != server);
    }

    pub(crate) fn clear(&self) {
        lock(&self.0).clear();
    }
}

/// Leading a read. Dropped without landing (its request panicked), it fails
/// those who joined rather than leave them waiting.
pub(crate) struct Lead<'a> {
    flights: &'a Flights,
    key: Key,
    flight: Arc<Flight>,
}

impl Lead<'_> {
    pub(crate) fn listed(&self) -> bool {
        lock(&self.flights.0)
            .get(&self.key)
            .is_some_and(|listed| Arc::ptr_eq(&listed.flight, &self.flight))
    }

    pub(crate) fn land(self, landed: Landed) -> Landed {
        self.flight.land(landed.clone());
        landed
    }
}

impl Drop for Lead<'_> {
    fn drop(&mut self) {
        let mut flights = lock(&self.flights.0);
        if flights
            .get(&self.key)
            .is_some_and(|listed| Arc::ptr_eq(&listed.flight, &self.flight))
        {
            flights.remove(&self.key);
        }
        drop(flights);
        self.flight.land(Err(Error::Refused(
            "the request ended without an answer".to_owned(),
        )));
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
