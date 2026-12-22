//! The engine's log, for View > Log: qBittorrent's main log and peers log
//! (`log/main`, `log/peers`; the native engine answers both from
//! libtorrent's alerts). Read only while the Log page shows, a few lines
//! more each time, and kept to the last [`KEPT`] of each. Addresses in
//! lines are masked as trackers' are everywhere else.
//!
//! Published as `log = { kind, levels, query, shown, total, error?, rows }`
//! while the page shows, `rows` a list of `{ id, time, level, text }`
//! newest first. `log_view = { kind? ("main" | "peers"), level? (a level to
//! show or hide: "normal" | "info" | "warning" | "critical"), query? }`
//! changes what shows, from any mod.

use {
    crate::{Provider, format, indexer_search::Rows},
    moonframe_core::{Data, SharedList},
    serde_json::{Value, json},
    std::{
        cell::RefCell,
        collections::VecDeque,
        sync::Arc,
        time::{Duration, Instant},
    },
};

/// Lines kept of each log.
const KEPT: usize = 5000;
/// How often the open log is read again.
const EVERY: Duration = Duration::from_secs(2);
/// qBittorrent's levels, by the bit it gives each.
const LEVELS: [(u8, &str); 4] = [(1, "normal"), (2, "info"), (4, "warning"), (8, "critical")];

#[derive(Debug, Clone, PartialEq)]
struct Line {
    id: i64,
    /// Unix seconds, as qBittorrent gives them.
    time: i64,
    level: u8,
    text: String,
}

pub(crate) struct Log {
    /// The server the lines came from: another starts afresh.
    server: String,
    main: VecDeque<Line>,
    peers: VecDeque<Line>,
    read_at: Option<Instant>,
    peers_shown: bool,
    /// The levels shown, as qBittorrent's bits.
    levels: u8,
    query: String,
    error: Option<String>,
    /// What the rows were last built from, and their list.
    published: RefCell<Option<(Shown, SharedList)>>,
}

/// What the rows shown depend on: which log, its length and last line,
/// the levels and the query.
type Shown = (bool, usize, i64, u8, String);

impl Default for Log {
    fn default() -> Self {
        Self {
            server: String::new(),
            main: VecDeque::new(),
            peers: VecDeque::new(),
            read_at: None,
            peers_shown: false,
            levels: 0b1111,
            query: String::new(),
            error: None,
            published: RefCell::new(None),
        }
    }
}

impl Log {
    fn lines(&self) -> &VecDeque<Line> {
        if self.peers_shown {
            &self.peers
        } else {
            &self.main
        }
    }

    /// The path that reads the open log from the last line kept: it comes
    /// back first unless the engine restarted and counts lines afresh.
    fn path(&self) -> String {
        let last = self.lines().back().map_or(-1, |line| line.id - 1);
        if self.peers_shown {
            format!("log/peers?last_known_id={last}")
        } else {
            format!(
                "log/main?normal=true&info=true&warning=true&critical=true&last_known_id={last}"
            )
        }
    }

    /// Keep what `answer` (a read of [`Self::path`]) holds. False when
    /// the engine restarted: the lines kept are dropped, to read afresh.
    fn take(&mut self, answer: &Value) -> bool {
        let peers = self.peers_shown;
        let read: Vec<Line> = answer
            .as_array()
            .into_iter()
            .flatten()
            .map(|entry| Self::line(entry, peers))
            .collect();
        let lines = if peers {
            &mut self.peers
        } else {
            &mut self.main
        };
        let last = lines.back().map_or(-1, |line| line.id);
        if let Some(kept) = lines.back()
            && read.iter().find(|line| line.id >= kept.id) != Some(kept)
        {
            lines.clear();
            // The new engine's lines may match the old ones' count and
            // last id: the rows published from the old ones go too.
            self.published.get_mut().take();
            return false;
        }
        lines.extend(read.into_iter().filter(|line| line.id > last));
        let excess = lines.len().saturating_sub(KEPT);
        lines.drain(..excess);
        true
    }

    /// One entry of a read of the main or the peers log.
    fn line(entry: &Value, peers: bool) -> Line {
        let id = entry["id"].as_i64().unwrap_or(-1);
        let (level, text) = if peers {
            let ip = entry["ip"].as_str().unwrap_or("");
            let what = if entry["blocked"] == true {
                "blocked"
            } else {
                "banned"
            };
            let reason = entry["reason"].as_str().unwrap_or("");
            let text = if reason.is_empty() {
                format!("{ip} was {what}")
            } else {
                format!("{ip} was {what}: {reason}")
            };
            (4, text)
        } else {
            let level = entry["type"]
                .as_u64()
                .and_then(|t| u8::try_from(t).ok())
                .filter(|t| LEVELS.iter().any(|(bit, _)| bit == t))
                .unwrap_or(1);
            (level, entry["message"].as_str().unwrap_or("").to_owned())
        };
        Line {
            id,
            time: entry["timestamp"].as_i64().unwrap_or(0),
            level,
            text: format::mask_addresses(&text),
        }
    }

    fn view(&mut self, change: &Value) {
        match change["kind"].as_str() {
            Some("peers") => self.peers_shown = true,
            Some("main") => self.peers_shown = false,
            _ => {},
        }
        if let Some(name) = change["level"].as_str()
            && let Some((bit, _)) = LEVELS.iter().find(|(_, n)| *n == name)
        {
            self.levels ^= bit;
        }
        if let Some(query) = change["query"].as_str() {
            self.query = query.to_owned();
        }
        self.read_at = None;
    }

    /// What the Log page shows.
    pub(crate) fn page(&self) -> Data {
        let query = self.query.to_lowercase();
        let key: Shown = (
            self.peers_shown,
            self.lines().len(),
            self.lines().back().map_or(-1, |line| line.id),
            self.levels,
            query.clone(),
        );
        let mut published = self.published.borrow_mut();
        let list = match &*published {
            Some((old, list)) if *old == key => list.clone(),
            _ => {
                let list = SharedList::new(Arc::new(Rows(self.rows(&query))));
                *published = Some((key, list.clone()));
                list
            },
        };
        let levels: Vec<&str> = LEVELS
            .iter()
            .filter(|(bit, _)| self.levels & bit != 0)
            .map(|(_, name)| *name)
            .collect();
        let meta = json!({
            "kind": if self.peers_shown { "peers" } else { "main" },
            "levels": levels,
            "query": self.query,
            "shown": list.len(),
            "total": self.lines().len(),
            "error": self.error,
        });
        let mut page = moonframe_providers::from_json(&meta).unwrap_or(Data::Nil);
        if let Data::Map(map) = &mut page {
            map.insert("rows".into(), Data::VirtualList(list));
        }
        page
    }

    /// The lines that pass the levels and `query` (lower case), newest
    /// first.
    fn rows(&self, query: &str) -> Vec<Data> {
        self.lines()
            .iter()
            .rev()
            .filter(|line| {
                (self.peers_shown || line.level & self.levels != 0)
                    && (query.is_empty() || line.text.to_lowercase().contains(query))
            })
            .map(|line| {
                let level = LEVELS
                    .iter()
                    .find(|(bit, _)| *bit == line.level)
                    .map_or("normal", |(_, name)| name);
                Data::map([
                    ("id", Data::from(line.id)),
                    ("time", clock(line.time).into()),
                    ("level", level.into()),
                    ("text", line.text.as_str().into()),
                ])
            })
            .collect()
    }
}

/// Local date and time of Unix seconds.
fn clock(seconds: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(seconds, 0)
        .single()
        .map(|time| time.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

impl Provider {
    /// `log_view`, from any mod. Returns whether it was one.
    pub(crate) fn receive_log(&mut self, message: &Value) -> bool {
        let Some(change) = message.get("log_view") else {
            return false;
        };
        self.engine_log.view(change);
        self.log_tick();
        true
    }

    /// Read the open log while its page shows, every few seconds.
    pub(crate) fn log_tick(&mut self) {
        let log = &mut self.engine_log;
        if self.choice.page != "log"
            || !self.connected
            || log.read_at.is_some_and(|at| at.elapsed() < EVERY)
        {
            return;
        }
        let Some(client) = &mut self.client else {
            return;
        };
        if log.server != client.url() {
            *log = Log {
                server: client.url().to_owned(),
                peers_shown: log.peers_shown,
                levels: log.levels,
                query: std::mem::take(&mut log.query),
                ..Log::default()
            };
        }
        log.read_at = Some(Instant::now());
        // A second read when the first finds the engine restarted.
        for _ in 0..2 {
            match client.get_json(&log.path()) {
                Ok(answer) => {
                    log.error = None;
                    if log.take(&answer) {
                        break;
                    }
                },
                Err(failure) => {
                    log.error = Some(format::mask_addresses(&failure.to_string()));
                    break;
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn rows(log: &Log) -> Vec<String> {
        let Some(Data::VirtualList(list)) = log.page().get("rows").cloned() else {
            panic!("rows are a list");
        };
        (0..list.len())
            .filter_map(|i| list.get(i))
            .map(|row| {
                row.get("text")
                    .and_then(Data::as_str)
                    .unwrap_or("")
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn lines_come_once_newest_first_with_addresses_masked() {
        let mut log = Log::default();
        let answer = json!([
            { "id": 0, "message": "Riptide started", "timestamp": 1, "type": 1 },
            { "id": 1, "message": "http://t.example/announce?passkey=SECRET failed", "timestamp": 2, "type": 4 },
        ]);
        log.take(&answer);
        log.take(&answer);
        assert_eq!(log.main.len(), 2);
        assert!(log.path().ends_with("last_known_id=0"));
        let shown = rows(&log);
        assert!(shown[0].starts_with("http://t.example/announce?passkey=••••••"));
        assert_eq!(shown[1], "Riptide started");
        log.view(&json!({ "level": "warning" }));
        assert_eq!(rows(&log), ["Riptide started"]);
        log.view(&json!({ "level": "warning", "query": "STARTED" }));
        assert_eq!(rows(&log), ["Riptide started"]);
        assert_eq!(log.page(), log.page());
    }

    #[test]
    fn a_restarted_engine_is_read_afresh() {
        let mut log = Log::default();
        let line =
            |id: i64, text: &str| json!({ "id": id, "message": text, "timestamp": 1, "type": 1 });
        assert!(log.take(&json!([line(0, "a"), line(1, "b"), line(2, "c")])));
        assert!(log.path().ends_with("last_known_id=1"));
        // The same engine: the last line kept comes back first.
        assert!(log.take(&json!([line(2, "c"), line(3, "d")])));
        assert_eq!(log.main.len(), 4);
        // Restarted with more lines than before: line 3 says something else.
        let before = rows(&log);
        assert!(!log.take(&json!([line(3, "started again"), line(4, "e")])));
        assert!(log.main.is_empty());
        assert!(log.path().ends_with("last_known_id=-1"));
        // The same count and last id as before, other lines: new rows.
        assert!(log.take(&json!([
            line(0, "w"),
            line(1, "x"),
            line(2, "y"),
            line(3, "z")
        ])));
        assert_eq!(rows(&log), ["z", "y", "x", "w"]);
        assert_eq!(before, ["d", "c", "b", "a"]);
        // Restarted with fewer: nothing comes back.
        assert!(!log.take(&json!([])));
        assert!(log.main.is_empty());
    }

    #[test]
    fn the_peers_log_says_who_was_blocked_and_why() {
        let mut log = Log::default();
        log.view(&json!({ "kind": "peers" }));
        assert!(log.path().starts_with("log/peers?last_known_id=-1"));
        log.take(&json!([
            { "id": 4, "ip": "10.0.0.9", "timestamp": 1, "blocked": true, "reason": "IP filter" },
        ]));
        assert_eq!(rows(&log), ["10.0.0.9 was blocked: IP filter"]);
        assert!(log.main.is_empty());
    }

    /// Against a real qBittorrent, as `tests::live_qbittorrent`.
    #[test]
    #[ignore = "needs a running qBittorrent"]
    fn live_log_reads_qbittorrent() {
        let _live = crate::tests::LIVE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut provider = Provider {
            client: Some(crate::qbit::Client::new(crate::account(&Value::Null))),
            ..Provider::default()
        };
        provider.refresh();
        assert!(provider.connected, "{:?}", provider.error);
        provider.choice.page = "log".to_owned();
        provider.log_tick();
        let log = &provider.engine_log;
        assert_eq!(log.error, None);
        let first = log.main.front().expect("qBittorrent logs its start");
        // Seconds, as the page's clock takes them.
        assert!(
            (1_000_000_000..100_000_000_000).contains(&first.time),
            "{first:?}"
        );
        assert!(!first.text.is_empty());
        let read = log.main.len();
        provider.engine_log.read_at = None;
        provider.log_tick();
        assert!(provider.engine_log.main.len() >= read);
        assert!(provider.engine_log.path().contains("last_known_id="));
        provider.receive_log(&json!({ "log_view": { "kind": "peers" } }));
        assert_eq!(provider.engine_log.error, None);
        assert!(provider.engine_log.page().get("rows").is_some());
    }

    #[test]
    fn only_the_last_lines_are_kept() {
        let mut log = Log::default();
        let many: Vec<Value> = (0..KEPT + 10)
            .map(|id| json!({ "id": id, "message": "x", "timestamp": 0, "type": 2 }))
            .collect();
        log.take(&Value::Array(many));
        assert_eq!(log.main.len(), KEPT);
        assert_eq!(log.main.front().unwrap().id, 10);
    }
}
