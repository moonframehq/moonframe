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
//! `{ show = { find?, stream?, limit?, open? } }` is for a page of the app's own
//! ([`log`]): it is told `{ log = … }`, the newest events of every stream, now
//! and as they change, until it sends `{ show = false }`.
//!
//! `app.events` is `{ available, error? }`: nothing of what is published, as
//! every mod reads `app`.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Mutex, PoisonError, mpsc},
};

use moonframe_bell::Bell;

// keep-sorted start
mod engine;
mod log;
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
    /// Another copy of the app published something, or may have: look for it.
    Elsewhere,
    /// This run of the app published it, and it is on disk.
    Published(Event),
    /// Plugins came, went, or were turned on or off: [`streams`] may give
    /// others.
    Packages,
}

static WATCHERS: Mutex<Vec<mpsc::Sender<News>>> = Mutex::new(Vec::new());

/// Hears the other copies of the app, once asked to.
static OTHERS: Mutex<Option<Bell>> = Mutex::new(None);

/// Tells of what happens from now on, in other copies of the app only after
/// [`listen_elsewhere`]. Never blocks a publisher; drop the
/// receiver to stop.
pub fn watch() -> mpsc::Receiver<News> {
    let (sender, receiver) = mpsc::channel();
    WATCHERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(sender);
    receiver
}

/// From now on [`watch`] tells of [`News::Elsewhere`] too, first of what may
/// have come before. Touches the disk the first time: not for the main thread.
pub fn listen_elsewhere() {
    listen_on(&OTHERS, || file().with_extension("bell"));
}

fn listen_on(others: &Mutex<Option<Bell>>, folder: impl FnOnce() -> PathBuf) {
    let mut others = others.lock().unwrap_or_else(PoisonError::into_inner);
    if others.is_some() {
        return;
    }
    // What this process publishes is told as it is.
    let bell = others.insert(Bell::new(folder()));
    bell.listen_outside(|| tell(&News::Elsewhere));
    tell(&News::Elsewhere);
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::time::Duration};

    #[test]
    fn a_watcher_hears_what_another_copy_of_the_app_published() {
        let dir = tempfile::tempdir().unwrap();
        let (news, others) = (watch(), Mutex::new(None));
        // Other tests publish meanwhile.
        let elsewhere = |wait| {
            std::iter::from_fn(|| news.recv_timeout(wait).ok()).any(|one| one == News::Elsewhere)
        };
        listen_on(&others, || dir.path().to_owned());
        assert!(elsewhere(Duration::from_secs(20)), "what came before");
        while elsewhere(Duration::from_millis(700)) {}
        // No process has this number.
        std::fs::write(dir.path().join("0-0"), "1").unwrap();
        assert!(elsewhere(Duration::from_secs(20)));
    }
}
