//! Only display fields cross the boundary. In particular, never forward
//! preferences, RSS feed addresses, tracker messages, or raw Web API errors.
use {
    super::{Answer, FAILED, PAGE, Session, Web, control},
    crate::{details, format, model::Torrent, now, options, view},
    serde_json::{Value, json},
};

fn rate(bytes: Option<i64>) -> String {
    match bytes {
        None => "Unknown".into(),
        Some(v) if v <= 0 => "Unlimited".into(),
        Some(v) => format::rate(v),
    }
}

fn address(url: &str) -> String {
    if matches!(url, "** [DHT] **" | "** [PeX] **" | "** [LSD] **") {
        return url.to_owned();
    }
    let Some((_, rest)) = url.split_once("://") else {
        return "Tracker".into();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority.rsplit('@').next().unwrap_or_default().to_owned()
}

fn row(t: &Torrent) -> Value {
    let (status, icon, tone) = t.look();
    json!({
        "id":t.hash, "name":t.name, "status":status, "icon":icon, "tone":tone,
        "size":format::size(t.size), "progress":t.progress, "percent":format!("{:.0}%", (t.progress*100.).floor()),
        "down":format::rate(t.down), "up":format::rate(t.up),
        "eta":if t.progress < 1. {format::eta(t.eta)} else {String::new()},
    })
}

impl<C: Web> Session<C> {
    pub(super) fn page(&self) -> Value {
        let choice = &self.choice;
        let status = view::status(&self.data.server);
        let selected = self.current()
            .find(|t| Some(t.hash.as_str()) == choice.selected.as_deref())
            .map(|t| {
                let fields = &self.data.torrents[&t.hash];
                let options = options::tab(fields);
                json!({
                    "row": row(t), "control": control(t.activity()),
                    "general":view::general(t, now()),
                    "peers":t.peers, "seeds":t.seeds, "tags":t.tags.join(", "),
                    "download":rate(fields.get("dl_limit").and_then(Value::as_i64)),
                    "upload":rate(fields.get("up_limit").and_then(Value::as_i64)),
                    "ratio":options["ratio"], "minutes":options["minutes"], "inactive":options["inactive"],
                })
            });
        let mut detail = Value::Null;
        if let Some(rows) = self.detail["rows"].as_array() {
            let start = self.detail["offset"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0)
                .min(rows.len());
            detail = json!({
                "tab":self.detail["tab"], "total":rows.len(), "offset":start,
                "rows":&rows[start..(start+PAGE).min(rows.len())],
            });
        }
        json!({"page":{
            "version":self.version, "api":format!("{}.{}", self.api.major, self.api.minor),
            "down":status["down"], "up":status["up"], "free":status["free"],
            "peers":status["peers"], "connection":status["connection"], "alt":status["alt_speeds"],
            "filter":choice.filter_id, "sort":choice.sort.word(), "descending":choice.descending,
            "total":self.torrents.len(), "count":self.visible.len(), "offset":choice.offset,
            "rows":self.current().map(row).collect::<Vec<_>>(), "selected":selected, "detail":detail,
        }})
    }

    pub(super) fn details(&mut self, tab: &str, hash: &str) -> Answer {
        let path = match tab {
            "files" => format!("torrents/files?hash={hash}"),
            "trackers" => format!("torrents/trackers?hash={hash}"),
            "peers" => format!("sync/torrentPeers?hash={hash}&rid=0"),
            _ => return Err(FAILED),
        };
        let raw = self.client.read(&path).map_err(|_| FAILED)?;
        let rows = match tab {
            "files" if raw.is_array() => view::file_rows(&raw),
            "peers" if raw["peers"].is_object() => details::peer_rows(&raw),
            "trackers" if raw.is_array() => {
                let trackers = view::tracker_rows(&raw, now());
                Value::Array(
                    trackers
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|r| {
                            json!({
                                "host":address(r["url"].as_str().unwrap_or_default()),
                                "status":r["status"], "tone":r["tone"], "next":r["next"],
                                "seeds":r["seeds"], "leeches":r["leeches"],
                            })
                        })
                        .collect(),
                )
            },
            _ => return Err(FAILED),
        };
        Ok(json!({"tab":tab,"rows":rows}))
    }

    pub(super) fn server(&mut self, tab: &str) -> Answer {
        if tab == "rules" {
            let raw = self.client.read("rss/rules").map_err(|_| FAILED)?;
            let rows: Vec<_> = raw
                .as_object()
                .ok_or(FAILED)?
                .iter()
                .map(|(name, rule)| {
                    json!({
                        "name":format::mask_addresses(name), "enabled":rule["enabled"] == true,
                        "category":rule["assignedCategory"].as_str().unwrap_or_default(),
                        "feeds":rule["affectedFeeds"].as_array().map_or(0, Vec::len),
                    })
                })
                .collect();
            return Ok(json!({"tab":tab,"rows":rows}));
        }
        let preferences = self.client.read("app/preferences").map_err(|_| FAILED)?;
        let fields = preferences.as_object().ok_or(FAILED)?;
        let mut rows = Vec::new();
        for (key, label) in [
            ("dl_limit", "Download limit"),
            ("up_limit", "Upload limit"),
            ("alt_dl_limit", "Alternative download"),
            ("alt_up_limit", "Alternative upload"),
            ("scheduler_enabled", "Speed schedule"),
            ("queueing_enabled", "Queueing"),
            ("max_active_downloads", "Active downloads"),
            ("max_active_uploads", "Active uploads"),
            ("max_ratio_enabled", "Ratio rule"),
            ("max_ratio", "Target ratio"),
            ("max_seeding_time_enabled", "Seeding time rule"),
            ("max_seeding_time", "Seeding minutes"),
            ("rss_processing_enabled", "RSS feeds"),
            ("rss_auto_downloading_enabled", "RSS auto-download"),
        ] {
            let Some(value) = fields.get(key) else {
                continue;
            };
            let display = match value {
                Value::Bool(true) => "On".into(),
                Value::Bool(false) => "Off".into(),
                Value::Number(n) if key.ends_with("_limit") => rate(n.as_i64()),
                Value::Number(n) => n.to_string(),
                _ => continue,
            };
            rows.push(json!([label, display]));
        }
        Ok(json!({"tab":tab,"rows":rows}))
    }
}
