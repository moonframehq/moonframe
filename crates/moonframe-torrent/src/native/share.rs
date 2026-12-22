//! A torrent's options as a sync shows them, in qBittorrent's names, and
//! which share limits are reached. libtorrent has none of its own: the
//! provider acts on what is due (`crate::options::share`), after its tracker rules
//! have had their say, and what fired stays fired across a restart.

use {
    super::{Native, options::Shown},
    moonframe_libtorrent::{Status, Toggle},
    serde_json::{Map, Value, json},
};

/// Uploaded over downloaded (over what is there, for a torrent added
/// complete).
pub(super) fn ratio(s: &Status) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    if s.all_time_download > 0 {
        s.all_time_upload as f64 / s.all_time_download as f64
    } else if s.total_done > 0 {
        s.all_time_upload as f64 / s.total_done as f64
    } else {
        0.0
    }
}

/// The option fields of a torrent's row.
pub(super) fn fields(s: &Status, shown: &Shown) -> Map<String, Value> {
    let t = &shown.torrent;
    let (max_ratio, max_minutes, max_inactive) = shown.limits;
    let Value::Object(map) = json!({
        // qBittorrent's queue position: from 1, and 0 when not queued.
        "priority": if s.options.queue_position >= 0 { s.options.queue_position + 1 } else { 0 },
        "dl_limit": t.down,
        "up_limit": t.up,
        "seq_dl": s.options.sequential,
        "f_l_piece_prio": t.first_last,
        "super_seeding": s.options.super_seeding,
        "force_start": !s.paused && !s.options.auto_managed,
        "auto_tmm": false,
        "ratio_limit": t.ratio,
        "seeding_time_limit": t.minutes,
        "inactive_seeding_time_limit": t.inactive,
        "max_ratio": max_ratio,
        "max_seeding_time": max_minutes,
        "max_inactive_seeding_time": max_inactive,
        "share_limit_action": t.action,
        "last_activity": shown.last_activity,
    }) else {
        return Map::new();
    };
    map
}

/// The action due on a complete torrent whose share limit is reached and
/// has not fired yet.
pub(super) fn due(s: &Status, shown: &Shown, now: i64) -> Option<&'static str> {
    if shown.torrent.fired || s.progress < 1.0 || !s.has_metadata {
        return None;
    }
    let (max_ratio, max_minutes, max_inactive) = shown.limits;
    let reached = (max_ratio >= 0.0 && ratio(s) >= max_ratio)
        || (max_minutes >= 0 && s.seeding_seconds >= max_minutes * 60)
        || (max_inactive >= 0 && now - shown.last_activity >= max_inactive * 60);
    let pending = match shown.action {
        "EnableSuperSeeding" => !s.options.super_seeding,
        _ => !s.paused,
    };
    (reached && pending).then_some(shown.action)
}

impl Native {
    /// The torrents whose share limit the last sync found reached, and the
    /// action each is due.
    pub(crate) fn share_due(&self) -> &[(String, &'static str)] {
        &self.share_due
    }

    /// Carry out a share-limit action, once: stop, or super seeding.
    pub(crate) fn fire_share(&mut self, hash: &str, action: &str) -> bool {
        let done = match action {
            "EnableSuperSeeding" => self.engine.set_option(hash, Toggle::SuperSeeding, true),
            _ => self.engine.pause(hash),
        };
        if done {
            self.options.edit(hash, |t| t.fired = true);
            self.share_due.retain(|(h, _)| h != hash);
        }
        done
    }
}
