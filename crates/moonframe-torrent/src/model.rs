//! A torrent as Riptide sees it, whatever engine runs it, and what its
//! state means: which filters it falls in, and how a row draws it.

use serde_json::{Map, Value};

/// One torrent's fields, read from an engine's own names.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Torrent {
    pub hash: String,
    pub name: String,
    pub size: i64,
    /// 0 to 1.
    pub progress: f64,
    /// The engine's own state word (qBittorrent's `stalledUP`).
    pub state: String,
    pub down: i64,
    pub up: i64,
    pub ratio: f64,
    pub eta: i64,
    /// Connected seeds and leechers, and how many the trackers know of.
    pub seeds: i64,
    pub seeds_total: i64,
    pub peers: i64,
    pub peers_total: i64,
    pub category: String,
    pub tags: Vec<String>,
    /// The tracker it last announced to with success; empty when none.
    pub tracker: String,
    /// `None` when the engine does not say.
    pub private: Option<bool>,
    pub tracker_error: bool,
    pub tracker_warning: bool,
    pub added: i64,
    pub completed: i64,
    pub seeding_time: i64,
    pub uploaded: i64,
    pub downloaded: i64,
    pub save_path: String,
    /// Version 1 and 2 info hashes; empty when the torrent has none.
    pub hash_v1: String,
    pub hash_v2: String,
    pub comment: String,
    /// The file, or the folder of files, the torrent holds.
    pub content_path: String,
    /// The place in the queue, from 1; 0 when not queued.
    pub queue: i64,
    /// Distributed copies among the peers; -1 when unknown.
    pub availability: f64,
    /// -2 the global limit, -1 none, -3 not told (the native engine).
    pub ratio_limit: f64,
    /// The share limits in force: ratio, seeding minutes, inactive
    /// minutes; below 0 none.
    pub limits: (f64, i64, i64),
}

impl Torrent {
    /// From qBittorrent's fields for the torrent `hash`.
    pub(crate) fn from_qbittorrent(hash: &str, fields: &Map<String, Value>) -> Self {
        let int = |key: &str| fields.get(key).and_then(Value::as_i64).unwrap_or(0);
        let float = |key: &str| fields.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let text = |key: &str| {
            fields
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        let flag = |key: &str| fields.get(key).and_then(Value::as_bool).unwrap_or(false);
        let tags = text("tags")
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_owned)
            .collect();
        Self {
            hash: hash.to_owned(),
            name: text("name"),
            size: int("size"),
            progress: float("progress").clamp(0.0, 1.0),
            state: text("state"),
            down: int("dlspeed"),
            up: int("upspeed"),
            ratio: float("ratio"),
            eta: int("eta"),
            seeds: int("num_seeds"),
            seeds_total: int("num_complete"),
            peers: int("num_leechs"),
            peers_total: int("num_incomplete"),
            category: text("category"),
            tags,
            tracker: text("tracker"),
            private: fields.get("private").and_then(Value::as_bool),
            // A tracker that answers with an error, or, for a private
            // torrent, one that cannot be reached at all: with no DHT to
            // fall back on, it is not announcing anywhere.
            tracker_error: flag("has_tracker_error")
                || (fields.get("private").and_then(Value::as_bool) == Some(true)
                    && flag("has_other_announce_error")),
            tracker_warning: flag("has_tracker_warning"),
            added: int("added_on"),
            completed: int("completion_on"),
            seeding_time: int("seeding_time"),
            uploaded: int("uploaded"),
            downloaded: int("downloaded"),
            hash_v1: Some(text("infohash_v1"))
                .filter(|h| !h.is_empty())
                .unwrap_or_else(|| {
                    if hash.len() == 40 {
                        hash.to_owned()
                    } else {
                        String::new()
                    }
                }),
            hash_v2: Some(text("infohash_v2"))
                .filter(|h| !h.is_empty())
                .unwrap_or_else(|| {
                    if hash.len() == 64 {
                        hash.to_owned()
                    } else {
                        String::new()
                    }
                }),
            comment: text("comment"),
            content_path: Some(text("content_path"))
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| {
                    let folder = text("save_path");
                    let name = text("name");
                    if folder.is_empty() || name.is_empty() {
                        String::new()
                    } else {
                        format!("{}/{name}", folder.trim_end_matches('/'))
                    }
                }),
            queue: int("priority").max(0),
            availability: fields
                .get("availability")
                .and_then(Value::as_f64)
                .unwrap_or(-1.0),
            ratio_limit: fields
                .get("ratio_limit")
                .and_then(Value::as_f64)
                .unwrap_or(-3.0),
            save_path: text("save_path"),
            limits: (
                fields
                    .get("max_ratio")
                    .and_then(Value::as_f64)
                    .unwrap_or(-1.0),
                fields
                    .get("max_seeding_time")
                    .and_then(Value::as_i64)
                    .unwrap_or(-1),
                fields
                    .get("max_inactive_seeding_time")
                    .and_then(Value::as_i64)
                    .unwrap_or(-1),
            ),
        }
    }

    /// What the torrent is doing, in Riptide's own few words.
    pub(crate) fn activity(&self) -> Activity {
        match self.state.as_str() {
            "error" | "missingFiles" => Activity::Error,
            "stoppedDL" | "stoppedUP" | "pausedDL" | "pausedUP" => Activity::Stopped,
            "checkingDL" | "checkingUP" | "checkingResumeData" | "moving" | "allocating" => {
                Activity::Checking
            },
            "queuedDL" | "queuedUP" => Activity::Queued,
            "stalledDL" => Activity::Stalled,
            "metaDL" | "forcedMetaDL" => Activity::Metadata,
            "downloading" | "forcedDL" => Activity::Downloading,
            "uploading" | "forcedUP" | "stalledUP" => Activity::Seeding,
            _ => Activity::Unknown,
        }
    }

    /// Whether it falls under a status filter.
    pub(crate) fn in_status(&self, status: Status) -> bool {
        let activity = self.activity();
        match status {
            Status::All => true,
            Status::Downloading => {
                matches!(
                    activity,
                    Activity::Downloading | Activity::Metadata | Activity::Stalled
                ) || (activity == Activity::Queued && self.progress < 1.0)
            },
            Status::Seeding => {
                activity == Activity::Seeding
                    || (activity == Activity::Queued && self.progress >= 1.0)
            },
            Status::Completed => self.progress >= 1.0,
            Status::Stopped => activity == Activity::Stopped,
            Status::Queued => activity == Activity::Queued,
            Status::Active => self.down > 0 || self.up > 0,
            Status::Stalled => self.state == "stalledDL" || self.state == "stalledUP",
            Status::Checking => activity == Activity::Checking,
            Status::Errored => activity == Activity::Error,
            Status::TrackerError => self.tracker_error,
        }
    }

    /// How its row shows its state: a label, an icon and a tone.
    pub(crate) fn look(&self) -> (&'static str, &'static str, &'static str) {
        if self.tracker_error && self.activity() != Activity::Error {
            return ("Tracker error", "triangle-alert", "danger");
        }
        match self.activity() {
            Activity::Error if self.state == "missingFiles" => {
                ("Missing files", "triangle-alert", "danger")
            },
            Activity::Error => ("Error", "triangle-alert", "danger"),
            Activity::Stopped => ("Stopped", "pause", "muted"),
            Activity::Checking if self.state == "moving" => ("Moving", "refresh-cw", "muted"),
            Activity::Checking => ("Checking", "refresh-cw", "muted"),
            Activity::Queued => ("Queued", "clock", "muted"),
            Activity::Stalled => ("Stalled", "clock", "warning"),
            Activity::Metadata => ("Fetching metadata", "arrow-down", "accent"),
            Activity::Downloading => ("Downloading", "arrow-down", "accent"),
            Activity::Seeding => ("Seeding", "arrow-up", "success"),
            Activity::Unknown => ("Unknown", "circle-help", "muted"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Activity {
    // keep-sorted start
    Checking,
    Downloading,
    Error,
    Metadata,
    Queued,
    Seeding,
    Stalled,
    Stopped,
    Unknown,
    // keep-sorted end
}

/// A status filter of the sidebar. A torrent can be under several.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    // keep-sorted start
    Active,
    All,
    Checking,
    Completed,
    Downloading,
    Errored,
    Queued,
    Seeding,
    Stalled,
    Stopped,
    TrackerError,
    // keep-sorted end
}

impl Status {
    /// The filter mods call `id`.
    pub(crate) fn parse(id: &str) -> Option<Self> {
        STATUSES
            .iter()
            .find(|(_, own, ..)| *own == id)
            .map(|(status, ..)| *status)
    }
}

/// The status filters, in the order the sidebar lists them: the id mods
/// know each by, its label and its icon.
pub(crate) const STATUSES: &[(Status, &str, &str, &str)] = &[
    (Status::All, "all", "All", "layers"),
    (
        Status::Downloading,
        "downloading",
        "Downloading",
        "arrow-down",
    ),
    (Status::Seeding, "seeding", "Seeding", "arrow-up"),
    (Status::Completed, "completed", "Completed", "check"),
    (Status::Stopped, "stopped", "Stopped", "pause"),
    (Status::Queued, "queued", "Queued", "list-ordered"),
    (Status::Active, "active", "Active", "activity"),
    (Status::Stalled, "stalled", "Stalled", "clock"),
    (Status::Checking, "checking", "Checking", "refresh-cw"),
    (Status::Errored, "errored", "Errored", "circle-x"),
    (
        Status::TrackerError,
        "tracker-error",
        "Tracker errors",
        "triangle-alert",
    ),
];
