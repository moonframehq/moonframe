//! What the native engine keeps of per-torrent options and the queue,
//! beside libtorrent's own fast-resume data: rate limits and first and last
//! pieces first (mirrored, so a sync needs no call per torrent), share
//! limits and whether each has fired, a name given in place of the
//! torrent's own, and the preferences for the queue and the global share
//! limits. One JSON file, `options.json`, beside `native.json`.
//!
//! libtorrent has no share limits of its own: the provider enforces them
//! on the poll it already runs (see `crate::options::share`), and a limit that fired
//! is remembered here, so a restart neither forgets nor repeats it.

use {
    moonframe_libtorrent::Queue,
    serde_json::{Map, Value, json},
    std::{
        collections::{BTreeMap, HashMap},
        fs,
        path::{Path, PathBuf},
    },
};

/// "Use the global limit", in qBittorrent's numbers.
pub(crate) const GLOBAL: i64 = -2;
/// "No limit".
pub(crate) const NONE: i64 = -1;

/// The preferences kept here, in qBittorrent's names, with its defaults.
/// Rates in KiB/s, times in minutes (the inactive timer in seconds).
fn defaults() -> Map<String, Value> {
    let Value::Object(map) = json!({
        "queueing_enabled": false,
        "max_active_downloads": 3,
        "max_active_uploads": 3,
        "max_active_torrents": 5,
        "dont_count_slow_torrents": true,
        "slow_torrent_dl_rate_threshold": 2,
        "slow_torrent_ul_rate_threshold": 2,
        "slow_torrent_inactive_timer": 60,
        "max_ratio_enabled": false,
        "max_ratio": 1.0,
        "max_seeding_time_enabled": false,
        "max_seeding_time": 1440,
        "max_inactive_seeding_time_enabled": false,
        "max_inactive_seeding_time": 1440,
        "max_ratio_act": 0,
    }) else {
        return Map::new();
    };
    map
}

/// One torrent's options.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Torrent {
    /// Bytes a second; 0 unlimited.
    pub up: i32,
    pub down: i32,
    pub first_last: bool,
    /// [`GLOBAL`], [`NONE`] or the limit (a ratio; minutes).
    pub ratio: f64,
    pub minutes: i64,
    pub inactive: i64,
    /// `Default` (the global action), `Stop` or `EnableSuperSeeding`.
    pub action: &'static str,
    /// The name shown instead of the torrent's own; empty: its own.
    pub name: String,
    /// Its share limit was reached and acted on.
    pub fired: bool,
}

impl Default for Torrent {
    fn default() -> Self {
        Self {
            up: 0,
            down: 0,
            first_last: false,
            #[allow(clippy::cast_precision_loss)]
            ratio: GLOBAL as f64,
            minutes: GLOBAL,
            inactive: GLOBAL,
            action: "Default",
            name: String::new(),
            fired: false,
        }
    }
}

impl Torrent {
    fn json(&self) -> Value {
        json!({
            "up": self.up, "down": self.down, "first_last": self.first_last,
            "ratio": self.ratio, "minutes": self.minutes, "inactive": self.inactive,
            "action": self.action, "name": self.name, "fired": self.fired,
        })
    }

    fn from_json(value: &Value) -> Self {
        let base = Self::default();
        let int = |key: &str, or: i64| value[key].as_i64().unwrap_or(or);
        let small = |key: &str| {
            value[key]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(0)
        };
        Self {
            up: small("up"),
            down: small("down"),
            first_last: value["first_last"] == true,
            ratio: value["ratio"].as_f64().unwrap_or(base.ratio),
            minutes: int("minutes", base.minutes),
            inactive: int("inactive", base.inactive),
            action: value["action"].as_str().map_or(base.action, action),
            name: value["name"].as_str().unwrap_or("").to_owned(),
            fired: value["fired"] == true,
        }
    }
}

/// A share-limit action Riptide carries out: stop, or super seeding.
/// Removing is left to the user.
pub(crate) fn action(name: &str) -> &'static str {
    match name {
        "Stop" => "Stop",
        "EnableSuperSeeding" => "EnableSuperSeeding",
        _ => "Default",
    }
}

/// What a torrent shows in a sync besides its engine status: its options,
/// the global limits they fall back on, and when it last moved data.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shown {
    pub torrent: Torrent,
    /// The limits in force: ratio, minutes, inactive minutes (-1: none).
    pub limits: (f64, i64, i64),
    /// The action in force: `Stop` or `EnableSuperSeeding`.
    pub action: &'static str,
    pub last_activity: i64,
}

/// The global share limits in force (-1: none) and their action, read
/// from the preferences when they change, not for each torrent of a sync.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Globals {
    ratio: f64,
    minutes: i64,
    inactive: i64,
    action: &'static str,
}

impl Globals {
    fn of(preferences: &Map<String, Value>) -> Self {
        let on = |key: &str| preferences.get(key) == Some(&Value::Bool(true));
        let int = |enabled: &str, key: &str| {
            on(enabled)
                .then(|| preferences.get(key).and_then(Value::as_i64))
                .flatten()
                .unwrap_or(NONE)
        };
        #[allow(clippy::cast_precision_loss)]
        Self {
            ratio: on("max_ratio_enabled")
                .then(|| preferences.get("max_ratio").and_then(Value::as_f64))
                .flatten()
                .unwrap_or(NONE as f64),
            minutes: int("max_seeding_time_enabled", "max_seeding_time"),
            inactive: int(
                "max_inactive_seeding_time_enabled",
                "max_inactive_seeding_time",
            ),
            action: if preferences.get("max_ratio_act").and_then(Value::as_i64) == Some(2) {
                "EnableSuperSeeding"
            } else {
                "Stop"
            },
        }
    }
}

pub(crate) struct Options {
    file: PathBuf,
    preferences: Map<String, Value>,
    globals: Globals,
    torrents: BTreeMap<String, Torrent>,
    /// When each torrent last moved data (seconds since the epoch), from
    /// when it was first seen: not kept across a restart, so an inactive
    /// limit never fires early, after a restart or on a new torrent.
    active: HashMap<String, i64>,
}

impl Options {
    pub(crate) fn load(folder: &Path) -> Self {
        let file = folder.join("options.json");
        let saved = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .unwrap_or(Value::Null);
        let mut preferences = defaults();
        if let Some(stored) = saved["preferences"].as_object() {
            merge(&mut preferences, stored);
        }
        let torrents = saved["torrents"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(hash, value)| (hash.clone(), Torrent::from_json(value)))
            .collect();
        Self {
            file,
            globals: Globals::of(&preferences),
            preferences,
            torrents,
            active: HashMap::new(),
        }
    }

    fn save(&self) {
        let torrents: Map<String, Value> = self
            .torrents
            .iter()
            .filter(|(_, t)| **t != Torrent::default())
            .map(|(hash, t)| (hash.clone(), t.json()))
            .collect();
        let value = json!({ "preferences": self.preferences, "torrents": torrents });
        let temporary = self.file.with_extension("json.tmp");
        if let Ok(text) = serde_json::to_string_pretty(&value)
            && fs::write(&temporary, text).is_ok()
        {
            let _ = fs::rename(&temporary, &self.file);
        }
    }

    /// The preferences kept here, for `app/preferences`.
    pub(crate) fn preferences(&self) -> &Map<String, Value> {
        &self.preferences
    }

    /// `app/setPreferences`: the keys kept here. Returns whether any was.
    pub(crate) fn set_preferences(&mut self, given: &Value) -> bool {
        let Some(given) = given.as_object() else {
            return false;
        };
        let before = self.preferences.clone();
        merge(&mut self.preferences, given);
        if self.preferences == before {
            return false;
        }
        // New global limits: a torrent whose limits or action they change
        // may fire again; one keeping its own stays as it was.
        let old = std::mem::replace(&mut self.globals, Globals::of(&self.preferences));
        if old != self.globals {
            for t in self.torrents.values_mut() {
                if effective(t, old) != effective(t, self.globals) {
                    t.fired = false;
                }
            }
        }
        self.save();
        true
    }

    /// libtorrent's queue settings from the preferences.
    pub(crate) fn queue(&self) -> Queue {
        let int = |key: &str| {
            self.preferences[key]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(-1)
        };
        Queue {
            enabled: self.preferences["queueing_enabled"] == true,
            downloads: int("max_active_downloads"),
            seeds: int("max_active_uploads"),
            total: int("max_active_torrents"),
            ignore_slow: self.preferences["dont_count_slow_torrents"] == true,
            slow_down: int("slow_torrent_dl_rate_threshold").max(0) * 1024,
            slow_up: int("slow_torrent_ul_rate_threshold").max(0) * 1024,
            slow_seconds: int("slow_torrent_inactive_timer").max(0),
        }
    }

    pub(crate) fn queueing(&self) -> bool {
        self.preferences["queueing_enabled"] == true
    }

    /// The torrents with first and last pieces first.
    pub(crate) fn first_last(&self) -> Vec<String> {
        self.torrents
            .iter()
            .filter(|(_, t)| t.first_last)
            .map(|(hash, _)| hash.clone())
            .collect()
    }

    pub(crate) fn torrent(&self, hash: &str) -> Torrent {
        self.torrents.get(hash).cloned().unwrap_or_default()
    }

    /// Change one torrent's options, and save them.
    pub(crate) fn edit(&mut self, hash: &str, change: impl FnOnce(&mut Torrent)) {
        change(self.torrents.entry(hash.to_owned()).or_default());
        self.save();
    }

    pub(crate) fn forget(&mut self, hash: &str) {
        self.active.remove(hash);
        if self.torrents.remove(hash).is_some() {
            self.save();
        }
    }

    /// What a sync shows of `hash`, noting whether it moved data now.
    pub(crate) fn shown(&mut self, hash: &str, moving: bool, now: i64) -> Shown {
        // A lookup first: no key is allocated on a quiet tick.
        let last_activity = match self.active.get_mut(hash) {
            Some(last) => {
                if moving {
                    *last = now;
                }
                *last
            },
            None => {
                self.active.insert(hash.to_owned(), now);
                now
            },
        };
        let torrent = self.torrent(hash);
        let (limits, action) = effective(&torrent, self.globals);
        Shown {
            torrent,
            limits,
            action,
            last_activity,
        }
    }
}

/// The limits and action in force for `torrent` under `globals`.
fn effective(torrent: &Torrent, globals: Globals) -> ((f64, i64, i64), &'static str) {
    #[allow(clippy::cast_precision_loss)]
    let ratio = match torrent.ratio {
        r if r == GLOBAL as f64 => globals.ratio,
        r if r < 0.0 => NONE as f64,
        r => r,
    };
    let minutes = |own: i64, global: i64| match own {
        GLOBAL => global,
        n if n < 0 => NONE,
        n => n,
    };
    let limits = (
        ratio,
        minutes(torrent.minutes, globals.minutes),
        minutes(torrent.inactive, globals.inactive),
    );
    let action = match torrent.action {
        "Default" => globals.action,
        other => other,
    };
    (limits, action)
}

/// Copy the known keys of `given` into `into`, each checked: counts from
/// -1, rates and times from 0 (-1 also "none" for times), a ratio from 0,
/// and only Riptide's two share-limit actions (stop, 0, or super seeding,
/// 2; qBittorrent's removals become a stop).
fn merge(into: &mut Map<String, Value>, given: &Map<String, Value>) {
    for (key, value) in given {
        let Some(current) = into.get(key) else {
            continue;
        };
        let checked = match key.as_str() {
            "max_ratio_act" => Some(json!(if value.as_i64() == Some(2) {
                2
            } else {
                0
            })),
            "max_ratio" => value.as_f64().filter(|r| *r >= 0.0).map(|r| json!(r)),
            _ if current.is_boolean() => value.as_bool().map(Value::Bool),
            _ => value.as_i64().filter(|n| *n >= -1).map(|n| json!(n)),
        };
        if let Some(checked) = checked {
            into.insert(key.clone(), checked);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use {super::*, std::env};

    #[test]
    fn new_global_limits_rearm_only_the_torrents_they_change() {
        let folder = env::temp_dir().join(format!("riptide-native-options-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut options = Options::load(&folder);
        let fire = |t: &mut Torrent| t.fired = true;
        options.edit("follows", fire);
        options.edit("own", |t| {
            (t.ratio, t.minutes, t.inactive, t.action) = (2.0, NONE, NONE, "Stop");
            t.fired = true;
        });
        options.edit("own ratio", |t| {
            t.ratio = 2.0;
            t.fired = true;
        });
        assert!(options.set_preferences(&json!({"max_ratio_enabled": true, "max_ratio": 1})));
        assert!(!options.torrent("follows").fired, "its limit changed");
        assert!(options.torrent("own").fired, "it keeps its own");
        assert!(
            options.torrent("own ratio").fired,
            "its ratio and action stay"
        );
        assert!(options.set_preferences(&json!({"max_ratio_act": 2})));
        assert!(!options.torrent("own ratio").fired, "its action changed");
        assert!(options.torrent("own").fired);
        // A torrent first seen now starts its idle clock now.
        assert_eq!(options.shown("new", false, 1_000).last_activity, 1_000);
        assert_eq!(options.shown("new", false, 5_000).last_activity, 1_000);
        let _ = fs::remove_dir_all(&folder);
    }
}
