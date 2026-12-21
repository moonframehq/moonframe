//! What moved since the last poll, read from the torrents' own all-time
//! counters (`uploaded`, `downloaded`) on the provider's thread. It costs
//! nothing on a poll where no torrent changed, and only looks at the
//! torrents whose fields changed otherwise.

use {
    crate::{format, sync::Maindata},
    serde_json::Value,
    std::collections::HashMap,
};

/// The longest pause between two polls that still counts as recorded: a
/// longer one (the engine was unreachable, the machine slept) is a gap,
/// and what moved in it is not put in the bucket after it.
const LONGEST: i64 = 10;

/// One torrent's traffic since the last poll, and where it is counted.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Moved {
    pub hash: String,
    pub name: String,
    pub category: String,
    /// The tracker's host, as the filters group trackers.
    pub tracker: String,
    pub down: i64,
    pub up: i64,
}

/// One poll's worth: when, how many seconds it covers, whether the VPN
/// guard held the torrents meanwhile, and what moved.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sample {
    pub at: i64,
    pub seconds: i64,
    pub held: bool,
    pub moved: Vec<Moved>,
}

/// The counters last seen for each torrent.
#[derive(Default)]
pub(crate) struct Sampler {
    /// Hash to (the version its counters were read at, downloaded, uploaded).
    seen: HashMap<String, (u64, i64, i64)>,
    /// The maindata revision last read: nothing changed while it holds.
    revision: u64,
    /// When the last connected poll was.
    last: Option<i64>,
}

impl Sampler {
    /// What moved since the last poll. A torrent seen for the first time
    /// sets its starting point and counts nothing: a counter only counts
    /// from when Riptide saw it. A counter that went back (the engine
    /// restarted, the torrent was removed and added again) counts zero
    /// and starts again from there. After a gap every counter starts
    /// again, so the gap's traffic never shows as a spike after it.
    pub(crate) fn sample(&mut self, data: &Maindata, at: i64, held: bool) -> Sample {
        let seconds = match self.last {
            Some(last) if (0..=LONGEST).contains(&(at - last)) => at - last,
            _ => {
                self.seen.clear();
                self.revision = 0;
                0
            },
        };
        self.last = Some(at);
        let mut sample = Sample {
            at,
            seconds,
            held,
            moved: Vec::new(),
        };
        if data.revision == self.revision {
            return sample;
        }
        self.revision = data.revision;
        for (hash, version) in &data.versions {
            if self
                .seen
                .get(hash)
                .is_some_and(|(seen, ..)| *seen == version.fields)
            {
                continue;
            }
            let Some(fields) = data.torrents.get(hash) else {
                continue;
            };
            let count = |key: &str| fields.get(key).and_then(Value::as_i64).unwrap_or(0);
            let (down, up) = (count("downloaded"), count("uploaded"));
            let Some(seen) = self.seen.get_mut(hash) else {
                self.seen.insert(hash.clone(), (version.fields, down, up));
                continue;
            };
            let before = std::mem::replace(seen, (version.fields, down, up));
            let moved_down = if down >= before.1 {
                down - before.1
            } else {
                0
            };
            let moved_up = if up >= before.2 {
                up - before.2
            } else {
                0
            };
            if moved_down == 0 && moved_up == 0 {
                continue;
            }
            let text = |key: &str| fields.get(key).and_then(Value::as_str).unwrap_or("");
            sample.moved.push(Moved {
                hash: hash.clone(),
                name: text("name").to_owned(),
                category: text("category").to_owned(),
                tracker: tracker(text("tracker")),
                down: moved_down,
                up: moved_up,
            });
        }
        if self.seen.len() > data.torrents.len() {
            self.seen.retain(|hash, _| data.torrents.contains_key(hash));
        }
        sample
    }

    /// The engine could not be reached: the next poll starts again,
    /// counting neither the time between nor what moved in it.
    pub(crate) fn pause(&mut self) {
        self.last = None;
    }
}

/// A tracker's host as the sidebar groups it; empty for none.
fn tracker(url: &str) -> String {
    if url.is_empty() {
        String::new()
    } else {
        format::tracker_name(url)
    }
}
