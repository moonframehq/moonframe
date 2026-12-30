//! The `events` native provider: streams of events plugins publish, kept on
//! disk, which every follower reads at its own pace.
//!
//! A topic keeps its last value only and says not who published it. A stream
//! has one owner, the mod its name starts with, and keeps its events: a
//! follower that was closed, or failed, hears each of them later.
//!
//! Messages, from any mod, which the app passes on as `{ by = { mod, package? },
//! msg }`: it says whose they are, and refuses to publish what a component of
//! another package sends.
//! - `{ publish = "reading", data, key? }`: adds an event to
//!   `<its mod>/reading`. A `key` the stream knows adds nothing.
//! - `{ follow = "weather/reading", from? = "now" | "start" }`: from `init`, at
//!   each launch. `from` counts the first time; later it goes on where it was.
//! - `{ ack = "weather/reading", seq }`: handled up to there; the next comes.
//! - `{ unfollow = "weather/reading" }`: stops, and forgets the place.
//!
//! One with an `id` is answered `{ events = "<action>", id, ok, error? }`,
//! without one only if it failed. `publish` is answered with `seq` once the
//! event is on disk, and `again = true` when its key was known; `follow` with
//! `seq`, the place, and `aside`.
//!
//! A follower hears one event at a time, `{ event = { stream, seq, by, at,
//! data, attempt, missed?, aside? } }`, in one of the windows it runs in. One
//! not acknowledged comes again after 30 seconds, then twice as long each
//! time, and as the follower comes back. After eight times it is set aside
//! (`{ events = "aside", stream, seq, aside }`) and the next comes. `missed` counts
//! those the stream no longer kept when their turn came.
//!
//! `app.events` is `{ available, error? }`: nothing of what is published, as
//! every mod reads `app`.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Mutex, PoisonError, mpsc},
};

// keep-sorted start
mod engine;
mod packages;
mod provider;
mod store;
// keep-sorted end

pub use provider::native;

/// One event of a stream.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// `<mod>/<name>`: the mod that owns it, and its name for it.
    pub stream: String,
    /// Its number in the stream, from 1.
    pub seq: i64,
    /// The mod that published it.
    pub by: String,
    /// When, in unix seconds.
    pub at: i64,
    pub data: serde_json::Value,
}

/// What [`watch`] tells of.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// This run of the app published it, and it is on disk.
    Published(Event),
    /// Plugins came, went, or were turned on or off: [`streams`] may give
    /// others.
    Packages,
}

static WATCHERS: Mutex<Vec<mpsc::Sender<News>>> = Mutex::new(Vec::new());

/// Tells of what happens from now on. Never blocks a publisher; drop the
/// receiver to stop.
pub fn watch() -> mpsc::Receiver<News> {
    let (sender, receiver) = mpsc::channel();
    WATCHERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(sender);
    receiver
}

/// The app is laid over other packages now. It only says so, and reads nothing.
pub fn packages_changed() {
    tell(&News::Packages);
}

fn announce(event: &Event) {
    tell(&News::Published(event.clone()));
}

fn tell(news: &News) {
    WATCHERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(|watcher| watcher.send(news.clone()).is_ok());
}

/// The newest event of a stream, with the package that published it, as
/// [`streams`] names it; opens the store read-only.
pub fn latest(stream: &str) -> Result<Option<(Event, String)>, String> {
    match store::Store::peek(&file())? {
        Some(store) => store.latest(stream),
        None => Ok(None),
    }
}

/// The streams there are, each with the package that published its newest
/// event, empty for a mod of the app's or the user's own. Those of a plugin
/// that was removed or turned off are kept, for when it is back, and not among
/// them.
pub fn streams() -> Result<BTreeMap<String, String>, String> {
    match store::Store::peek(&file())? {
        Some(store) => present(&store, &mut packages::Packages::of_this_app()),
        None => Ok(BTreeMap::new()),
    }
}

fn present(
    store: &store::Store,
    packages: &mut packages::Packages,
) -> Result<BTreeMap<String, String>, String> {
    packages.changed();
    let mut streams = store.streams()?;
    streams.retain(|_, package| package.is_empty() || packages.has(package));
    Ok(streams)
}

/// Each app has a state folder of its own, and each of its profiles a file.
fn file() -> PathBuf {
    moonframe_packages::paths::state_dir().join(match moonframe_providers::profile() {
        Some(profile) => format!("events-{profile}.sqlite"),
        None => "events.sqlite".to_owned(),
    })
}
