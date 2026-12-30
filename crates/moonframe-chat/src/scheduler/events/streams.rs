//! Hands streams to the service: as the app starts or something changes there,
//! and as an event is published. All on the scheduler's own threads.
use {
    super::*,
    moonframe_events::Event as Published,
    std::{
        collections::{BTreeMap, BTreeSet},
        sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    },
};

/// What a check's result can hold is 32 KiB, with the rest of it.
const MAX_DATA: usize = 24 * 1024;
/// How often the streams are read again when they change meanwhile.
const TRIES: usize = 3;

/// Where events come from: the app's store, or a test's.
pub(super) trait Source: Send + Sync {
    /// Each stream, with the package it comes from.
    fn streams(&self) -> Result<BTreeMap<String, String>, String>;
    /// Its newest event with the package that one is from, read together.
    fn latest(&self, stream: &str) -> Result<Option<(Published, String)>, String>;
}

struct Stored;

impl Source for Stored {
    fn streams(&self) -> Result<BTreeMap<String, String>, String> {
        moonframe_events::streams()
    }

    fn latest(&self, stream: &str) -> Result<Option<(Published, String)>, String> {
        moonframe_events::latest(stream)
    }
}

/// Sends the service one operator request.
pub(super) type Tell = Box<dyn Fn(&str, V) -> Result<V> + Send + Sync>;

/// As the service last heard and said.
struct Known {
    all: BTreeMap<String, String>,
    watched: BTreeSet<String>,
}

struct Shared {
    source: Box<dyn Source>,
    tell: Tell,
    /// Nothing before the service was reached once. Held while telling it, so
    /// that an older event can't follow a newer one.
    known: Mutex<Option<Known>>,
}

pub(in super::super) struct Streams(Arc<Shared>);

impl Streams {
    pub(in super::super) fn start(home: &Home) -> Self {
        let home = home.clone();
        Self::with(
            Box::new(Stored),
            Box::new(move |op, args| home.tell_streams(op, &args)),
            moonframe_events::watch(),
        )
    }

    /// Listens from here on. What was published before comes with `sync`.
    pub(super) fn with(
        source: Box<dyn Source>,
        tell: Tell,
        published: mpsc::Receiver<Published>,
    ) -> Self {
        let shared = Arc::new(Shared {
            source,
            tell,
            known: Mutex::new(None),
        });
        let weak = Arc::downgrade(&shared);
        if let Err(e) = thread::Builder::new()
            .name("schedule-streams".into())
            .spawn(move || listen(&weak, &published))
        {
            tracing::warn!("scheduler: cannot listen to events: {e}")
        }
        Self(shared)
    }

    /// Tells the service of the streams there are, and brings those it says
    /// are watched up to date.
    pub(in super::super) fn sync(&self) -> Result<()> {
        self.0.sync(&mut held(&self.0.known))
    }
}

pub(super) fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn listen(shared: &Weak<Shared>, published: &mpsc::Receiver<Published>) {
    while let Ok(event) = published.recv() {
        let mut streams = BTreeSet::from([event.stream]);
        streams.extend(published.try_iter().map(|event| event.stream));
        let Some(shared) = shared.upgrade() else {
            return;
        };
        if let Err(e) = shared.hear(&streams) {
            tracing::warn!("scheduler: events not handed over: {e}")
        }
    }
}

impl Shared {
    fn hear(&self, streams: &BTreeSet<String>) -> Result<()> {
        let mut known = held(&self.known);
        let Some(now) = known.as_ref() else {
            return Ok(());
        };
        if !streams.iter().all(|stream| now.all.contains_key(stream))
            || !self.publish(now, streams.intersection(&now.watched))?
        {
            return self.sync(&mut known);
        }
        Ok(())
    }

    fn sync(&self, known: &mut Option<Known>) -> Result<()> {
        for _ in 0..TRIES {
            let all = self.source.streams().map_err(anyhow::Error::msg)?;
            let names: Vec<_> = all.keys().collect();
            let reply = (self.tell)("streams", json!({"streams":names,"packages":all}))?;
            let watched: BTreeSet<String> = serde_json::from_value(reply["watched"].clone())?;
            let now = known.insert(Known { all, watched });
            if self.publish(now, now.watched.iter())? {
                return Ok(());
            }
        }
        bail!("the streams keep changing")
    }

    /// Hands over the newest event of each. One that fails leaves the others.
    /// `false`, with nothing handed over, when the streams or the packages they
    /// come from are no longer those the service knows: what was read may be
    /// another plugin's.
    fn publish<'a>(
        &self,
        known: &Known,
        streams: impl Iterator<Item = &'a String>,
    ) -> Result<bool> {
        let mut outcome = Ok(true);
        let mut newest = vec![];
        for stream in streams {
            match self.source.latest(stream) {
                // Approved for another plugin of that name.
                Ok(Some((_, package)))
                    if known.all.get(stream).is_some_and(|of| *of != package) =>
                {
                    return Ok(false);
                },
                Ok(event) => newest.push((stream, event.map(|(event, _)| event))),
                Err(e) => outcome = Err(anyhow::Error::msg(e).context(format!("Events {stream}"))),
            }
        }
        if !newest.is_empty() && self.source.streams().map_err(anyhow::Error::msg)? != known.all {
            return Ok(false);
        }
        for (stream, event) in newest {
            let told = match event {
                Some(event) => snapshot(&event),
                None => json!({"stream":stream,"seq":0,"at":0,"result":{}}),
            };
            if let Err(e) = (self.tell)("stream", told) {
                outcome = Err(e.context(format!("Events {stream}")));
            }
        }
        outcome
    }
}

fn snapshot(event: &Published) -> V {
    let mut told = json!({
        "stream":event.stream,
        "plugin":event.by,
        "seq":event.seq,
        "at":chrono::DateTime::from_timestamp(event.at, 0).map(|at| at.to_rfc3339()),
    });
    let size = event.data.to_string().len();
    if size > MAX_DATA {
        told["left_out"] = json!(format!(
            "The event's data is too large to show here: {size} bytes."
        ));
    } else {
        told["data"] = event.data.clone();
    }
    json!({"stream":event.stream,"seq":event.seq,"at":event.at,"result":{"event":told}})
}
