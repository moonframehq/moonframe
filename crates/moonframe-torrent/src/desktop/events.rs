//! What happened to the torrents, read from each `sync/maindata` answer as
//! it comes (only the torrents it names): added, finished downloading, a
//! tracker that started failing. It also keeps which are downloading and
//! seeding, for the Dock and for keeping the computer awake, without
//! reading every torrent on every tick.

use {
    crate::{
        model::{Activity, Torrent},
        sync::Maindata,
    },
    serde_json::Value,
    std::collections::BTreeSet,
};

#[derive(Default)]
pub(crate) struct Observer {
    /// Whether a whole list came: before one, nothing is news.
    ready: bool,
    known: BTreeSet<String>,
    /// Not complete yet: the Dock's progress is over these.
    pub(crate) incomplete: BTreeSet<String>,
    /// Seen downloading: one of these reaching 100% has completed.
    downloading: BTreeSet<String>,
    pub(crate) seeding: BTreeSet<String>,
    failing: BTreeSet<String>,
    halted: BTreeSet<String>,
    pub(crate) added: Vec<String>,
    pub(crate) completed: Vec<String>,
    pub(crate) started_failing: Vec<String>,
    /// Those that became stopped.
    pub(crate) stopped: Vec<String>,
}

/// The fields whose change can mean an event.
const WATCHED: &[&str] = &[
    "progress",
    "state",
    "has_tracker_error",
    "has_other_announce_error",
];

impl Observer {
    /// Take one answer in, `data` already updated with it.
    pub(crate) fn observe(&mut self, data: &Maindata, delta: &Value) {
        let full = delta["full_update"] == true;
        if full || !self.ready {
            // A first answer, a reconnect or another server: what is there
            // now is where things start, not news.
            *self = Self {
                ready: true,
                ..Self::default()
            };
            for (hash, fields) in &data.torrents {
                self.see(hash, &Torrent::from_qbittorrent(hash, fields), false);
            }
            return;
        }
        for hash in delta["torrents_removed"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            self.forget(hash);
        }
        for (hash, change) in delta["torrents"].as_object().into_iter().flatten() {
            let new = !self.known.contains(hash);
            if !new && !WATCHED.iter().any(|key| change.get(*key).is_some()) {
                continue;
            }
            if let Some(fields) = data.torrents.get(hash) {
                self.see(hash, &Torrent::from_qbittorrent(hash, fields), true);
            }
        }
    }

    fn forget(&mut self, hash: &str) {
        for set in [
            &mut self.known,
            &mut self.incomplete,
            &mut self.downloading,
            &mut self.seeding,
            &mut self.failing,
            &mut self.halted,
        ] {
            set.remove(hash);
        }
    }

    fn see(&mut self, hash: &str, t: &Torrent, news: bool) {
        if self.known.insert(hash.to_owned()) && news {
            self.added.push(hash.to_owned());
        }
        let activity = t.activity();
        let done = t.progress >= 1.0;
        if done {
            self.incomplete.remove(hash);
        } else {
            self.incomplete.insert(hash.to_owned());
        }
        if !done
            && matches!(
                activity,
                Activity::Downloading | Activity::Stalled | Activity::Metadata
            )
        {
            self.downloading.insert(hash.to_owned());
        } else if done
            && matches!(
                activity,
                Activity::Seeding | Activity::Stopped | Activity::Queued
            )
        {
            if self.downloading.remove(hash) && news {
                self.completed.push(hash.to_owned());
            }
        } else if matches!(activity, Activity::Checking | Activity::Error) {
            // A recheck reaching 100% is not a download completing.
            self.downloading.remove(hash);
        }
        if activity == Activity::Stopped {
            if self.halted.insert(hash.to_owned()) && news {
                self.stopped.push(hash.to_owned());
            }
        } else {
            self.halted.remove(hash);
        }
        if activity == Activity::Seeding {
            self.seeding.insert(hash.to_owned());
        } else {
            self.seeding.remove(hash);
        }
        if t.tracker_error {
            if self.failing.insert(hash.to_owned()) && news {
                self.started_failing.push(hash.to_owned());
            }
        } else {
            self.failing.remove(hash);
        }
    }
}

/// How one server's downloads stand, or several summed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Downloads {
    /// Bytes of the torrents downloading, and how many of them are there.
    pub(crate) size: f64,
    pub(crate) done: f64,
    /// How many are downloading.
    pub(crate) active: usize,
    /// Whether any is seeding.
    pub(crate) seeding: bool,
}

impl Downloads {
    pub(crate) fn add(self, other: &Self) -> Self {
        Self {
            size: self.size + other.size,
            done: self.done + other.done,
            active: self.active + other.active,
            seeding: self.seeding || other.seeding,
        }
    }

    /// The overall progress, 0 to 1.
    pub(crate) fn fraction(&self) -> f64 {
        if self.size > 0.0 {
            self.done / self.size
        } else {
            0.0
        }
    }
}

/// How the torrents download, over the incomplete ones only.
pub(crate) fn downloads(observer: &Observer, data: &Maindata) -> Downloads {
    let mut out = Downloads {
        seeding: !observer.seeding.is_empty(),
        ..Downloads::default()
    };
    for hash in &observer.incomplete {
        let Some(fields) = data.torrents.get(hash) else {
            continue;
        };
        let t = Torrent::from_qbittorrent(hash, fields);
        if matches!(
            t.activity(),
            Activity::Downloading | Activity::Stalled | Activity::Metadata
        ) {
            out.active += 1;
            #[allow(clippy::cast_precision_loss)]
            let bytes = t.size.max(0) as f64;
            out.size += bytes;
            out.done += bytes * t.progress;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        super::{Observer, downloads},
        crate::sync::Maindata,
        serde_json::{Value, json},
    };

    fn feed(o: &mut Observer, data: &mut Maindata, delta: &Value) {
        data.apply(delta);
        o.observe(data, delta);
    }

    #[test]
    fn only_news_counts_after_the_first_answer() {
        let mut o = Observer::default();
        let mut data = Maindata::default();
        feed(
            &mut o,
            &mut data,
            &json!({"full_update":true,"torrents":{
                "seed":{"state":"stalledUP","progress":1.0,"has_tracker_error":true},
                "dl":{"state":"downloading","progress":0.5,"size":100},
            }}),
        );
        assert!(o.added.is_empty() && o.completed.is_empty() && o.started_failing.is_empty());
        assert_eq!(
            (downloads(&o, &data).fraction(), downloads(&o, &data).active),
            (0.5, 1)
        );
        assert_eq!(o.seeding.len(), 1);
        feed(
            &mut o,
            &mut data,
            &json!({"torrents":{
                "new":{"state":"downloading","progress":0.0,"size":300},
                "dl":{"state":"uploading","progress":1.0},
                "seed":{"has_tracker_error":false},
            }}),
        );
        assert_eq!(o.added, ["new"]);
        assert_eq!(o.completed, ["dl"]);
        assert_eq!(
            (downloads(&o, &data).fraction(), downloads(&o, &data).active),
            (0.0, 1)
        );
        feed(
            &mut o,
            &mut data,
            &json!({"torrents":{"seed":{"has_tracker_error":true}}}),
        );
        assert_eq!(o.started_failing, ["seed"]);
        // A recheck that reaches 100% completes nothing.
        feed(
            &mut o,
            &mut data,
            &json!({"torrents":{"new":{"state":"checkingDL","progress":0.4}}}),
        );
        feed(
            &mut o,
            &mut data,
            &json!({"torrents":{"new":{"state":"stalledUP","progress":1.0}}}),
        );
        assert_eq!(o.completed, ["dl"]);
        assert_eq!(downloads(&o, &data).active, 0);
        feed(&mut o, &mut data, &json!({"torrents_removed":["seed"]}));
        assert_eq!(o.seeding.len(), 2);
    }

    /// What the desktop side adds to each poll: reading a delta of 500
    /// changed torrents out of 10,000, and the Dock's sum.
    #[test]
    #[ignore = "a benchmark: cargo test --release bench -- --ignored"]
    fn bench_observe() {
        let mut o = Observer::default();
        let mut data = Maindata::default();
        let torrents: serde_json::Map<String, Value> = (0..10_000)
            .map(|i| {
                let state = if i % 10 == 0 { "downloading" } else { "stalledUP" };
                let progress = if i % 10 == 0 { 0.5 } else { 1.0 };
                (format!("{i:040x}"), json!({"state":state,"progress":progress,"size":1_000_000,"name":format!("t{i}")}))
            })
            .collect();
        feed(
            &mut o,
            &mut data,
            &json!({"full_update":true,"torrents":torrents}),
        );
        let mut times = Vec::new();
        for round in 0..50 {
            let changed: serde_json::Map<String, Value> = (0..500)
                .map(|i| {
                    (
                        format!("{:040x}", i * 20),
                        json!({"progress": 0.5 + f64::from(round) / 200.0}),
                    )
                })
                .collect();
            let delta = json!({"torrents": changed});
            data.apply(&delta);
            let start = std::time::Instant::now();
            o.observe(&data, &delta);
            let sum = downloads(&o, &data);
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(sum.active, 1000);
        }
        times.sort_by(f64::total_cmp);
        println!(
            "desktop observe at 10k (500 changed): median {:.2} ms, max {:.2} ms",
            times[times.len() / 2],
            times[times.len() - 1]
        );
    }
}
