//! The native engine's log, as qBittorrent's `log/main` and `log/peers`
//! answer theirs: what libtorrent's alerts said, and the peers it blocked,
//! numbered from 0 and kept to the last [`KEPT`] of each. Addresses in a
//! line are masked before it is kept.

use {
    super::{Native, routes::Query},
    crate::qbit::Failure,
    moonframe_libtorrent::LogLine,
    serde_json::{Value, json},
    std::{
        collections::VecDeque,
        time::{SystemTime, UNIX_EPOCH},
    },
};

/// Lines kept of each log.
const KEPT: usize = 2000;

#[derive(Default)]
pub(super) struct Ring {
    main: VecDeque<Value>,
    peers: VecDeque<Value>,
    next: i64,
}

impl Ring {
    /// A ring whose first line says the engine started.
    pub(super) fn started(version: &str) -> Self {
        let mut ring = Self::default();
        ring.take(vec![LogLine {
            level: 1,
            message: format!("Riptide's engine started: {version}"),
            ..LogLine::default()
        }]);
        ring
    }

    pub(super) fn take(&mut self, lines: Vec<LogLine>) {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        for line in lines {
            let id = self.next;
            self.next += 1;
            let message = crate::format::mask_addresses(&line.message);
            let (list, entry) = if line.peer {
                (
                    &mut self.peers,
                    json!({ "id": id, "ip": line.ip, "timestamp": timestamp, "blocked": true, "reason": message }),
                )
            } else {
                (
                    &mut self.main,
                    json!({ "id": id, "message": message, "timestamp": timestamp, "type": line.level }),
                )
            };
            list.push_back(entry);
            let excess = list.len().saturating_sub(KEPT);
            list.drain(..excess);
        }
    }
}

/// The lines after `last_known_id` (all with -1 or none).
fn after(list: &VecDeque<Value>, query: &Query) -> Value {
    let last = query.param("last_known_id").parse::<i64>().unwrap_or(-1);
    list.iter()
        .filter(|entry| entry["id"].as_i64().is_some_and(|id| id > last))
        .cloned()
        .collect()
}

/// `log/main`, with qBittorrent's level switches (`normal=false` hides
/// them; each is shown when not given).
pub(super) fn main(native: &mut Native, query: &Query) -> Result<Value, Failure> {
    let shown = |name: &str| query.given(name).is_none_or(|v| v != "false");
    let wanted: i64 = [(1, "normal"), (2, "info"), (4, "warning"), (8, "critical")]
        .iter()
        .filter(|(_, name)| shown(name))
        .map(|(bit, _)| bit)
        .sum();
    let Value::Array(lines) = after(&native.log.main, query) else {
        return Ok(Value::Array(Vec::new()));
    };
    Ok(lines
        .into_iter()
        .filter(|entry| entry["type"].as_i64().is_some_and(|t| t & wanted != 0))
        .collect())
}

/// `log/peers`.
pub(super) fn peers(native: &mut Native, query: &Query) -> Result<Value, Failure> {
    Ok(after(&native.log.peers, query))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_numbered_kept_and_masked() {
        let mut ring = Ring::started("v0.1.0");
        ring.take(vec![
            LogLine {
                level: 4,
                message: "http://t.example/SECRET/announce: timed out".to_owned(),
                ..LogLine::default()
            },
            LogLine {
                peer: true,
                level: 4,
                message: "blocked peer: IP filter".to_owned(),
                ip: "10.0.0.9".to_owned(),
            },
        ]);
        assert_eq!(ring.main.len(), 2);
        assert_eq!(ring.main[1]["id"], 1);
        assert!(!ring.main[1].to_string().contains("SECRET"));
        assert_eq!(ring.peers[0]["ip"], "10.0.0.9");
        assert_eq!(ring.peers[0]["id"], 2);
        let many = (0..KEPT + 5).map(|_| LogLine::default()).collect();
        ring.take(many);
        assert_eq!(ring.main.len(), KEPT);
    }
}
