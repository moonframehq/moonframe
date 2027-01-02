//! Hands streams to the service: as the app starts or something changes there,
//! and as an event is published, here or by another copy of the app, or a plugin
//! is turned on or off. All on the scheduler's own threads.
use {
    super::*,
    moonframe_events::{Event as Published, News},
    std::{
        collections::{BTreeMap, BTreeSet},
        sync::{
            Arc, Mutex, MutexGuard, PoisonError, Weak,
            atomic::{AtomicBool, Ordering},
        },
    },
};

/// What a check's result can hold is 32 KiB, with the rest of it.
const MAX_DATA: usize = 24 * 1024;
/// How often the streams are read again when they change meanwhile.
const TRIES: usize = 3;
/// How soon what could not be handed over is tried again, twice as late each
/// time, up to the last.
const AGAIN: Duration = Duration::from_secs(1);
const LATEST_AGAIN: Duration = Duration::from_secs(60);

/// Where events come from: the app's store, or a test's.
pub(super) trait Source: Send + Sync {
    /// Each stream, with the package it comes from.
    fn streams(&self) -> Result<BTreeMap<String, String>, String>;
    /// Its newest event with the package that one is from, read together.
    fn latest(&self, stream: &str) -> Result<Option<(Published, String)>, String>;
    /// Has the news tell of other copies of the app too. Asked again, it does
    /// nothing.
    fn listen_elsewhere(&self);
}

struct Stored;

impl Source for Stored {
    fn streams(&self) -> Result<BTreeMap<String, String>, String> {
        moonframe_events::streams()
    }

    fn latest(&self, stream: &str) -> Result<Option<(Published, String)>, String> {
        moonframe_events::latest(stream)
    }

    fn listen_elsewhere(&self) {
        moonframe_events::listen_elsewhere();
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
    /// Whether the user has schedules on: else nothing is tried again.
    on: Box<dyn Fn() -> bool + Send + Sync>,
    /// Something was not handed over, and a thread waits to try again.
    behind: AtomicBool,
}

pub(in super::super) struct Streams(Arc<Shared>);

impl Streams {
    pub(in super::super) fn start(home: &Home) -> Self {
        let (home, enabled) = (home.clone(), home.dir.join("enabled"));
        Self::with(
            Box::new(Stored),
            Box::new(move |op, args| home.tell_streams(op, &args)),
            Box::new(move || enabled.is_file()),
            moonframe_events::watch(),
        )
    }

    /// Listens from here on. What was published before comes with `sync`.
    pub(super) fn with(
        source: Box<dyn Source>,
        tell: Tell,
        on: Box<dyn Fn() -> bool + Send + Sync>,
        news: mpsc::Receiver<News>,
    ) -> Self {
        let shared = Arc::new(Shared {
            source,
            tell,
            known: Mutex::new(None),
            on,
            behind: AtomicBool::new(false),
        });
        let weak = Arc::downgrade(&shared);
        if let Err(e) = thread::Builder::new()
            .name("schedule-streams".into())
            .spawn(move || listen(&weak, &news))
        {
            tracing::warn!("scheduler: cannot listen to events: {e}")
        }
        Self(shared)
    }

    /// Tells the service of the streams there are, and brings those it says
    /// are watched up to date. What fails is tried again by itself.
    pub(in super::super) fn sync(&self) -> Result<()> {
        let done = self.0.sync(&mut held(&self.0.known));
        if done.is_err() {
            try_again(&self.0);
        }
        done
    }
}

pub(super) fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn listen(shared: &Weak<Shared>, news: &mpsc::Receiver<News>) {
    while let Ok(first) = news.recv() {
        let (mut streams, mut packages, mut elsewhere) = (BTreeSet::new(), false, false);
        for one in std::iter::once(first).chain(news.try_iter()) {
            match one {
                News::Published(event) => _ = streams.insert(event.stream),
                News::Packages => packages = true,
                News::Elsewhere => elsewhere = true,
            }
        }
        let Some(shared) = shared.upgrade() else {
            return;
        };
        if let Err(e) = shared.hear(&streams, packages, elsewhere) {
            tracing::warn!("scheduler: events not handed over: {e}");
            try_again(&shared);
        }
    }
}

/// Brings the service up to date a little later: a stream may be quiet for days
/// after the event that did not reach it. One thread at a time, while something
/// is behind.
fn try_again(shared: &Arc<Shared>) {
    if shared.behind.swap(true, Ordering::AcqRel) {
        return;
    }
    let weak = Arc::downgrade(shared);
    let started = thread::Builder::new()
        .name("schedule-streams-again".into())
        .spawn(move || {
            let mut delay = AGAIN;
            loop {
                thread::sleep(delay);
                let Some(shared) = weak.upgrade() else {
                    return;
                };
                // Let go of while it is held: one that fails after this starts
                // another.
                let mut known = held(&shared.known);
                // Turned on again, it is brought up to date by that.
                if !(shared.on)() || shared.sync(&mut known).is_ok() {
                    shared.behind.store(false, Ordering::Release);
                    return;
                }
                delay = (delay * 2).min(LATEST_AGAIN);
            }
        });
    if let Err(e) = started {
        shared.behind.store(false, Ordering::Release);
        tracing::warn!("scheduler: cannot try the events again: {e}")
    }
}

impl Shared {
    /// What was published, and whether the plugins changed: the events of one
    /// turned off are withdrawn before a check may read them. Another copy of
    /// the app does not say what it published: all that is watched is read.
    fn hear(&self, streams: &BTreeSet<String>, packages: bool, elsewhere: bool) -> Result<()> {
        let mut known = held(&self.known);
        let Some(now) = known.as_ref() else {
            return Ok(());
        };
        let heard = if elsewhere {
            &now.watched
        } else {
            streams
        };
        if packages
            || (elsewhere && self.source.streams().map_err(anyhow::Error::msg)? != now.all)
            || !streams.iter().all(|stream| now.all.contains_key(stream))
            || !self.publish(now, heard.intersection(&now.watched))?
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
            // Only once there is a service to tell.
            self.source.listen_elsewhere();
            let now = known.insert(Known { all, watched });
            if self.publish(now, now.watched.iter())? {
                return Ok(());
            }
        }
        bail!("the streams keep changing")
    }

    /// Hands over the newest event of each. One that fails leaves the others.
    /// `false` when the streams or the packages they come from are no longer
    /// those the service was told: what was read may be another plugin's. The
    /// service refuses such an event too, as another copy of the app may have
    /// told it of other packages meanwhile.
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
            let mut told = match event {
                Some(event) => snapshot(&event),
                None => json!({"stream":stream,"seq":0,"at":0,"result":{}}),
            };
            told["package"] = json!(known.all.get(stream));
            match (self.tell)("stream", told) {
                Ok(reply) if reply["refused"] == true => outcome = outcome.map(|_| false),
                Ok(_) => {},
                Err(e) => outcome = Err(e.context(format!("Events {stream}"))),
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
