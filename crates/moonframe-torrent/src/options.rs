//! Per-torrent options and queue moves, on either engine through the
//! same Web API calls: `options = { hashes, dl_limit?, up_limit? (KiB/s),
//! share = { ratio, minutes, inactive, action }?, sequential?,
//! first_last?, super_seeding?, force_start?, name?, folder = { old, new }? }`
//! and `queue = { hashes, move = "up" | "down" | "top" | "bottom" }`.
//!
//! A share limit whose action stops torrents is refused, with the reason,
//! while it could stop one before its trackers' minimum.
//!
//! Published: `selected.options` (the chosen torrent's limits, share
//! limits, switches and queue place) and `queueing` (see `share.rs`).

use {
    crate::{
        Provider,
        model::Torrent,
        policies::share::Limits,
        qbit::{Client, Failure},
        storage::{invalid, relative},
        vpn,
    },
    serde_json::{Map, Value, json},
};

#[cfg(test)]
mod live;
#[cfg(all(test, feature = "native"))]
mod native_tests;
mod share;

/// "Use the global limit" and "no limit", in qBittorrent's numbers.
const GLOBAL: i64 = -2;
const NONE: i64 = -1;

/// The hashes of a request, each a torrent's info hash.
fn hashes(request: &Value) -> Result<Vec<String>, Failure> {
    let ids: Vec<String> = request["hashes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    if ids.is_empty() {
        return Err(invalid("Select a torrent first"));
    }
    if ids
        .iter()
        .any(|h| h.len() != 40 || !h.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return Err(invalid("Invalid torrent ID"));
    }
    Ok(ids)
}

/// KiB/s as typed (text or a number) to bytes a second: None when not
/// given, 0 (unlimited) when cleared.
fn rate(value: &Value) -> Result<Option<i64>, Failure> {
    let text = match value {
        Value::Null => return Ok(None),
        Value::String(text) if text.trim().is_empty() => return Ok(Some(0)),
        Value::String(text) => text.trim().to_owned(),
        other => other.to_string(),
    };
    text.parse::<f64>()
        .ok()
        .filter(|n| (0.0..=2_000_000.0).contains(n) && n.fract() == 0.0)
        .map(|n| Some(n as i64 * 1024))
        .ok_or_else(|| invalid("Use whole KiB/s, or 0 for unlimited"))
}

/// One share limit as typed: `global`, `none`, or a number (whole minutes
/// unless `ratio`).
fn limit(value: &Value, ratio: bool) -> Result<f64, Failure> {
    #[allow(clippy::cast_precision_loss)]
    match value.as_str().map(str::trim) {
        None | Some("global" | "") => Ok(GLOBAL as f64),
        Some("none") => Ok(NONE as f64),
        Some(text) => text
            .parse::<f64>()
            .ok()
            .filter(|n| *n >= 0.0 && n.is_finite() && (ratio || n.fract() == 0.0))
            .ok_or_else(|| {
                invalid(if ratio {
                    "Enter a ratio of 0 or more"
                } else {
                    "Enter whole minutes"
                })
            }),
    }
}

impl Provider {
    fn client(&mut self) -> Result<&mut Client, Failure> {
        self.client
            .as_mut()
            .filter(|_| self.connected)
            .ok_or_else(|| invalid("Connect first"))
    }

    /// `options = { hashes, ... }`: each option given, in turn.
    pub(crate) fn options_action(&mut self, request: &Value) -> Result<String, Failure> {
        let ids = hashes(request)?;
        let joined = ids.join("|");
        let mut done = Vec::new();
        for (key, path) in [
            ("dl_limit", "torrents/setDownloadLimit"),
            ("up_limit", "torrents/setUploadLimit"),
        ] {
            if let Some(bytes) = rate(&request[key])? {
                self.client()?
                    .post_form(path, &[("hashes", &joined), ("limit", &bytes.to_string())])?;
                done.push("speed limits");
            }
        }
        if let Some(share) = request.get("share") {
            self.share_limits(&ids, share)?;
            done.push("share limits");
        }
        for (key, field, path) in [
            ("sequential", "seq_dl", "torrents/toggleSequentialDownload"),
            (
                "first_last",
                "f_l_piece_prio",
                "torrents/toggleFirstLastPiecePrio",
            ),
        ] {
            let Some(wanted) = request[key].as_bool() else {
                continue;
            };
            // The API only toggles: switch only those the other way.
            let differ: Vec<&str> = ids
                .iter()
                .filter(|h| {
                    self.data.torrents.get(*h).and_then(|f| f[field].as_bool()) != Some(wanted)
                })
                .map(String::as_str)
                .collect();
            if !differ.is_empty() {
                self.client()?
                    .post_form(path, &[("hashes", &differ.join("|"))])?;
            }
            done.push("download order");
        }
        for (key, path) in [
            ("super_seeding", "torrents/setSuperSeeding"),
            ("force_start", "torrents/setForceStart"),
        ] {
            let Some(on) = request[key].as_bool() else {
                continue;
            };
            if key == "force_start" && on && self.guard.as_ref().is_some_and(vpn::Guard::holds) {
                return Err(invalid(
                    "The VPN is down: torrents stay stopped until it is back",
                ));
            }
            self.client()?.post_form(path, &[
                ("hashes", &joined),
                (
                    "value",
                    if on {
                        "true"
                    } else {
                        "false"
                    },
                ),
            ])?;
            done.push(if key == "force_start" {
                "force start"
            } else {
                "super seeding"
            });
        }
        if let Some(name) = request["name"].as_str() {
            let name = name.trim();
            if ids.len() != 1 || name.is_empty() || name.contains(['\n', '\r', '\0']) {
                return Err(invalid("Enter a name for one torrent"));
            }
            self.client()?
                .post_form("torrents/rename", &[("hash", &ids[0]), ("name", name)])?;
            done.push("name");
        }
        if let Some(folder) = request.get("folder") {
            let text = |k: &str| folder[k].as_str().unwrap_or("").trim().trim_matches('/');
            let (old, new) = (text("old"), text("new"));
            if ids.len() != 1 || !relative(old) || !relative(new) {
                return Err(invalid(
                    "Enter the folder's path inside the torrent, and its new one",
                ));
            }
            // A folder shared with a cross-seed would move out from under it.
            crate::storage::check_remote(self.client()?, &ids)?;
            self.client()?.post_form("torrents/renameFolder", &[
                ("hash", &ids[0]),
                ("oldPath", old),
                ("newPath", new),
            ])?;
            done.push("folder name");
        }
        if done.is_empty() {
            return Err(invalid("Nothing to change"));
        }
        done.dedup();
        let mut sentence = format!("Saved {}", done.join(", "));
        if ids.len() > 1 {
            sentence.push_str(&format!(" for {} torrents", ids.len()));
        }
        Ok(sentence)
    }

    /// `torrents/setShareLimits`, unless the limits would stop a torrent
    /// before its trackers' minimum.
    fn share_limits(&mut self, ids: &[String], share: &Value) -> Result<(), Failure> {
        let ratio = limit(&share["ratio"], true)?;
        #[allow(clippy::cast_possible_truncation)]
        let (minutes, inactive) = (
            limit(&share["minutes"], false)? as i64,
            limit(&share["inactive"], false)? as i64,
        );
        let action = share["action"]
            .as_str()
            .filter(|a| matches!(*a, "Stop" | "EnableSuperSeeding"))
            .unwrap_or("Default");
        let global = self.client()?.get_json("app/preferences")?;
        let stops = match action {
            "Default" => global["max_ratio_act"].as_i64() != Some(2),
            other => other == "Stop",
        };
        if stops {
            let resolved = resolve(ratio, minutes, inactive, &global);
            let policies = self.policies.index(&self.data, false);
            for hash in ids {
                let Some(fields) = self.data.torrents.get(hash) else {
                    continue;
                };
                let torrent = Torrent::from_qbittorrent(hash, fields);
                if let Some(reason) = policies.stops_early(&torrent, resolved) {
                    return Err(invalid(&format!(
                        "These limits would stop {} early: {reason}. Raise them, or super seed instead",
                        torrent.name
                    )));
                }
            }
        }
        // qBittorrent 5.2 requires `shareLimitAction`; older ones ignore it.
        let (ratio, minutes, inactive, ids) = (
            ratio.to_string(),
            minutes.to_string(),
            inactive.to_string(),
            ids.join("|"),
        );
        let fields = [
            ("hashes", ids.as_str()),
            ("ratioLimit", ratio.as_str()),
            ("seedingTimeLimit", minutes.as_str()),
            ("inactiveSeedingTimeLimit", inactive.as_str()),
            ("shareLimitAction", action),
        ];
        self.client()?
            .post_form("torrents/setShareLimits", &fields)?;
        Ok(())
    }

    /// `queue = { hashes, move }`: up, down, to the top or the bottom.
    pub(crate) fn queue_action(&mut self, request: &Value) -> Result<String, Failure> {
        let ids = hashes(request)?;
        let (path, done) = match request["move"].as_str() {
            Some("up") => ("torrents/increasePrio", "Moved up the queue"),
            Some("down") => ("torrents/decreasePrio", "Moved down the queue"),
            Some("top") => ("torrents/topPrio", "Moved to the top of the queue"),
            Some("bottom") => ("torrents/bottomPrio", "Moved to the bottom of the queue"),
            _ => return Err(invalid("Choose up, down, top or bottom")),
        };
        let queued = ids.iter().any(|h| {
            self.data
                .torrents
                .get(h)
                .and_then(|f| f["priority"].as_i64())
                .is_some_and(|p| p > 0)
        });
        if !queued {
            return Err(invalid(
                "Not in the queue: only unfinished torrents are, while queueing is on in Settings",
            ));
        }
        self.client()?
            .post_form(path, &[("hashes", &ids.join("|"))])?;
        Ok(done.to_owned())
    }
}

/// The limits in force for per-torrent ones that may say "global".
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn resolve(ratio: f64, minutes: i64, inactive: i64, global: &Value) -> Limits {
    let on = |key: &str| global[key] == true;
    let ratio = if ratio == GLOBAL as f64 {
        if on("max_ratio_enabled") {
            global["max_ratio"].as_f64().unwrap_or(-1.0)
        } else {
            -1.0
        }
    } else {
        ratio
    };
    let time = |own: i64, enabled: &str, key: &str| match own {
        GLOBAL if on(enabled) => global[key].as_i64().unwrap_or(NONE),
        GLOBAL => NONE,
        n => n,
    };
    (
        ratio,
        time(minutes, "max_seeding_time_enabled", "max_seeding_time"),
        time(
            inactive,
            "max_inactive_seeding_time_enabled",
            "max_inactive_seeding_time",
        ),
    )
}

/// The Options tab of the selected torrent, from its fields: limits in
/// KiB/s (empty: unlimited), share limits as typed (`global`, `none`, or
/// the value), the switches, and its queue place.
pub(crate) fn tab(fields: &Map<String, Value>) -> Value {
    let int = |key: &str| fields.get(key).and_then(Value::as_i64).unwrap_or(0);
    let flag = |key: &str| fields.get(key).and_then(Value::as_bool).unwrap_or(false);
    let kib = |key: &str| {
        let bytes = int(key);
        if bytes > 0 {
            (bytes / 1024).to_string()
        } else {
            String::new()
        }
    };
    let shown = |key: &str| match fields.get(key).and_then(Value::as_f64) {
        None => "global".to_owned(),
        Some(n) if n <= -2.0 => "global".to_owned(),
        Some(n) if n < 0.0 => "none".to_owned(),
        Some(n) => {
            let text = format!("{n:.2}");
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        },
    };
    json!({
        "dl_limit": kib("dl_limit"),
        "up_limit": kib("up_limit"),
        "ratio": shown("ratio_limit"),
        "minutes": shown("seeding_time_limit"),
        "inactive": shown("inactive_seeding_time_limit"),
        "action": fields.get("share_limit_action").and_then(Value::as_str).unwrap_or("Default"),
        "sequential": flag("seq_dl"),
        "first_last": flag("f_l_piece_prio"),
        "super_seeding": flag("super_seeding"),
        "force_start": flag("force_start"),
        "queue": int("priority").max(0),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_cleared_rate_is_unlimited_and_folders_stay_inside() {
        assert_eq!(rate(&Value::Null).unwrap(), None, "not given: unchanged");
        assert_eq!(rate(&json!(" ")).unwrap(), Some(0), "cleared: unlimited");
        assert_eq!(rate(&json!("512")).unwrap(), Some(512 * 1024));
        assert!(rate(&json!("1.5")).is_err());
        for bad in ["..\\..\\elsewhere", "a/../b", "/abs", "C:\\x", "a\\b", ""] {
            assert!(!relative(bad), "{bad}");
        }
        assert!(relative("Season 1/Extras"));
    }
}
