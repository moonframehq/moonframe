//! The queue and the global share limits, as Settings shows them
//! (`queueing = "read" | { ... }`, published as `queueing`), and the share
//! limits the native engine has none of: acted on here, on the poll the
//! provider already runs, once each, never on a torrent its tracker rule
//! still protects.

use {
    crate::{Provider, qbit::Failure, storage::invalid},
    serde_json::{Map, Value, json},
};

/// The keys Settings shows and sends: whole numbers from -1 (counts) or 0,
/// switches, and one ratio.
const COUNTS: &[&str] = &[
    "max_active_downloads",
    "max_active_uploads",
    "max_active_torrents",
];
const NUMBERS: &[&str] = &[
    "slow_torrent_dl_rate_threshold",
    "slow_torrent_ul_rate_threshold",
    "slow_torrent_inactive_timer",
    "max_seeding_time",
    "max_inactive_seeding_time",
];
const SWITCHES: &[&str] = &[
    "queueing_enabled",
    "dont_count_slow_torrents",
    "max_ratio_enabled",
    "max_seeding_time_enabled",
    "max_inactive_seeding_time_enabled",
];

/// A number as typed (text or a number), within `low..=99999`.
fn whole(value: &Value, low: i64) -> Option<i64> {
    let n = match value {
        Value::String(text) => text.trim().parse::<i64>().ok()?,
        other => other.as_f64().filter(|n| n.fract() == 0.0)? as i64,
    };
    (low..=99_999).contains(&n).then_some(n)
}

/// The changes Settings sent, checked, in qBittorrent's names.
fn checked(input: &Value) -> Result<Map<String, Value>, Failure> {
    let mut out = Map::new();
    for (keys, low) in [(COUNTS, -1), (NUMBERS, 0)] {
        for key in keys {
            match input.get(*key) {
                None | Some(Value::Null) => {},
                Some(Value::String(text)) if text.trim().is_empty() => {},
                Some(value) => {
                    let n = whole(value, low)
                        .ok_or_else(|| invalid("Enter whole numbers (-1 for no limit)"))?;
                    out.insert((*key).to_owned(), json!(n));
                },
            }
        }
    }
    for key in SWITCHES {
        if let Some(on) = input.get(*key).and_then(Value::as_bool) {
            out.insert((*key).to_owned(), json!(on));
        }
    }
    match input.get("max_ratio") {
        None | Some(Value::Null) => {},
        Some(Value::String(text)) if text.trim().is_empty() => {},
        Some(value) => {
            let ratio = value
                .as_str()
                .map_or_else(|| value.as_f64(), |t| t.trim().parse().ok())
                .filter(|r: &f64| (0.0..=9999.0).contains(r))
                .ok_or_else(|| invalid("Enter a ratio from 0 to 9999"))?;
            out.insert("max_ratio".to_owned(), json!(ratio));
        },
    }
    // Stop, or super seeding: Riptide never removes a torrent on its own.
    if let Some(action) = input.get("max_ratio_act").and_then(Value::as_str) {
        out.insert(
            "max_ratio_act".to_owned(),
            json!(if action == "EnableSuperSeeding" {
                2
            } else {
                0
            }),
        );
    }
    Ok(out)
}

/// The global limits in force once `changes` are made over `current`.
fn global_limits(current: &Value, changes: &Map<String, Value>) -> (f64, i64, i64) {
    let get = |key: &str| changes.get(key).unwrap_or(&current[key]).clone();
    let on = |key: &str| get(key) == true;
    (
        if on("max_ratio_enabled") {
            get("max_ratio").as_f64().unwrap_or(-1.0)
        } else {
            -1.0
        },
        if on("max_seeding_time_enabled") {
            get("max_seeding_time").as_i64().unwrap_or(-1)
        } else {
            -1
        },
        if on("max_inactive_seeding_time_enabled") {
            get("max_inactive_seeding_time").as_i64().unwrap_or(-1)
        } else {
            -1
        },
    )
}

impl Provider {
    /// `queueing = "read"` or the changes: saved, then read back.
    pub(crate) fn queueing_action(&mut self, request: &Value) -> Result<String, Failure> {
        let client = self
            .client
            .as_mut()
            .filter(|_| self.connected)
            .ok_or_else(|| invalid("Connect first"))?;
        let mut current = client.get_json("app/preferences")?;
        let read = request == "read";
        if !read {
            let changes = checked(request)?;
            let act = changes
                .get("max_ratio_act")
                .unwrap_or(&current["max_ratio_act"])
                .as_i64();
            if act != Some(2)
                && let Some(reason) = self
                    .policies
                    .global_stops_early(global_limits(&current, &changes))
            {
                return Err(invalid(&format!(
                    "These global limits would stop torrents early: {reason}. Raise them, or super seed instead"
                )));
            }
            client.post_form("app/setPreferences", &[(
                "json",
                &Value::Object(changes).to_string(),
            )])?;
            current = client.get_json("app/preferences")?;
        }
        let mut shown = Map::new();
        for key in COUNTS
            .iter()
            .chain(NUMBERS)
            .chain(SWITCHES)
            .chain(&["max_ratio"])
        {
            shown.insert((*key).to_owned(), current[*key].clone());
        }
        shown.insert(
            "max_ratio_act".to_owned(),
            json!(if current["max_ratio_act"] == 2 {
                "EnableSuperSeeding"
            } else {
                "Stop"
            }),
        );
        self.queueing = Value::Object(shown);
        Ok(if read {
            String::new()
        } else {
            "Queue and share limits saved".to_owned()
        })
    }

    /// Act on the share limits the native engine found reached: once each,
    /// and a stop never while a tracker rule still protects the torrent
    /// (it waits, and the Trackers review shows it held).
    #[cfg(not(feature = "native"))]
    pub(crate) fn enforce_share_limits(&mut self) {}

    #[cfg(feature = "native")]
    pub(crate) fn enforce_share_limits(&mut self) {
        let Some(crate::qbit::Client::Native(native)) = &mut self.client else {
            return;
        };
        if native.share_due().is_empty() {
            return;
        }
        let due = native.share_due().to_vec();
        let index = self.policies.index(&self.data, false);
        let mut fired = Vec::new();
        for (hash, action) in due {
            let Some(fields) = self.data.torrents.get(&hash) else {
                continue;
            };
            let torrent = crate::model::Torrent::from_qbittorrent(&hash, fields);
            if action == "Stop" && index.risk(&torrent) {
                continue;
            }
            if native.fire_share(&hash, action) {
                fired.push((torrent.name, action));
            }
        }
        drop(index);
        for (name, action) in fired {
            let title = if action == "Stop" {
                format!("Stopped {name}")
            } else {
                format!("Super seeding {name}")
            };
            self.notify("success", title, "Its share limit was reached".to_owned());
        }
    }
}
