//! What the mods get as `app.torrent`, built from the engine's torrents and
//! the user's choices (filter, search, sort, selection). Every string is
//! formatted here, so a view only lays it out.

use {
    crate::{
        format,
        model::{STATUSES, Torrent},
        sync::Maindata,
    },
    serde_json::{Map, Value, json},
    std::{cmp::Ordering, collections::BTreeMap},
};

/// What the user chose, kept by the provider (not the mods) so every mod
/// sees the same.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choice {
    /// `status`, `category`, `tag` or `tracker`.
    pub filter_kind: String,
    pub filter_id: String,
    pub query: String,
    pub sort: String,
    pub descending: bool,
    pub selected: Option<String>,
    /// The detail tab: general, trackers, peers or files.
    pub tab: String,
    /// The page shown: torrents, trackers, library or rss.
    pub page: String,
    pub review: String,
    pub offset: usize,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            filter_kind: "status".to_owned(),
            filter_id: "all".to_owned(),
            query: String::new(),
            sort: "name".to_owned(),
            descending: false,
            selected: None,
            tab: "general".to_owned(),
            page: "torrents".to_owned(),
            review: "trackers".to_owned(),
            offset: 0,
        }
    }
}

/// The sidebar: every filter with how many torrents it holds.
pub(crate) fn filters(data: &Maindata, all: &[Torrent]) -> Value {
    let status: Vec<Value> = STATUSES
        .iter()
        .map(|&(id, label, icon)| {
            let count = all.iter().filter(|t| t.in_status(id)).count();
            json!({ "id": id, "label": label, "icon": icon, "count": count })
        })
        .collect();

    let mut categories: Vec<Value> = data
        .categories
        .keys()
        .map(|name| {
            let count = all.iter().filter(|t| &t.category == name).count();
            json!({ "id": name, "label": name, "count": count })
        })
        .collect();
    let uncategorized = all.iter().filter(|t| t.category.is_empty()).count();
    categories.push(json!({ "id": "", "label": "Uncategorized", "count": uncategorized }));

    let mut tags: Vec<Value> = data
        .tags
        .iter()
        .map(|tag| {
            let count = all.iter().filter(|t| t.tags.contains(tag)).count();
            json!({ "id": tag, "label": tag, "count": count })
        })
        .collect();
    let untagged = all.iter().filter(|t| t.tags.is_empty()).count();
    tags.push(json!({ "id": "", "label": "Untagged", "count": untagged }));

    json!({
        "status": status,
        "categories": categories,
        "tags": tags,
        "trackers": trackers(data, all),
    })
}

/// Trackers grouped by host: a private tracker often has several announce
/// URLs (http and https, a backup). Each says whether its torrents are
/// private and how many have a tracker error.
fn trackers(data: &Maindata, all: &[Torrent]) -> Vec<Value> {
    let by_hash: BTreeMap<&str, &Torrent> = all.iter().map(|t| (t.hash.as_str(), t)).collect();
    let mut hosts: BTreeMap<String, std::collections::BTreeSet<&str>> = BTreeMap::new();
    for (url, hashes) in &data.trackers {
        let entry = hosts.entry(format::tracker_name(url)).or_default();
        entry.extend(
            hashes
                .iter()
                .map(String::as_str)
                .filter(|h| by_hash.contains_key(h)),
        );
    }
    let mut out: Vec<Value> = hosts
        .into_iter()
        .map(|(host, hashes)| {
            let torrents: Vec<&Torrent> = hashes
                .iter()
                .filter_map(|h| by_hash.get(h).copied())
                .collect();
            let private = !torrents.is_empty() && torrents.iter().all(|t| t.private == Some(true));
            let errors = torrents.iter().filter(|t| t.tracker_error).count();
            json!({
                "id": host,
                "label": host,
                "count": torrents.len(),
                "private": private,
                "errors": errors,
            })
        })
        .collect();
    let trackerless = all
        .iter()
        .filter(|t| {
            !data
                .trackers
                .values()
                .any(|hashes| hashes.contains(&t.hash))
        })
        .count();
    if trackerless > 0 {
        out.push(json!({ "id": "", "label": "Trackerless", "count": trackerless, "private": false, "errors": 0 }));
    }
    out
}

/// Whether `torrent` passes the filter and the search.
pub(crate) fn shown(data: &Maindata, choice: &Choice, torrent: &Torrent) -> bool {
    let passes = match choice.filter_kind.as_str() {
        "category" => torrent.category == choice.filter_id,
        "tag" if choice.filter_id.is_empty() => torrent.tags.is_empty(),
        "tag" => torrent.tags.contains(&choice.filter_id),
        "tracker" => {
            let mut urls = data
                .trackers
                .iter()
                .filter(|(_, hashes)| hashes.contains(&torrent.hash))
                .map(|(url, _)| url);
            if choice.filter_id.is_empty() {
                urls.next().is_none()
            } else {
                urls.any(|url| format::tracker_name(url) == choice.filter_id)
            }
        },
        _ => torrent.in_status(&choice.filter_id),
    };
    passes && matches_query(&choice.query, &torrent.name)
}

/// Every word of the query is somewhere in the name, case aside.
fn matches_query(query: &str, name: &str) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    let name = name.to_lowercase();
    query
        .split_whitespace()
        .all(|word| name.contains(&word.to_lowercase()))
}

fn compare(a: &Torrent, b: &Torrent, key: &str) -> Ordering {
    match key {
        "size" => a.size.cmp(&b.size),
        "progress" => a.progress.total_cmp(&b.progress),
        "status" => a.look().0.cmp(b.look().0),
        "seeds" => a.seeds.cmp(&b.seeds),
        "peers" => a.peers.cmp(&b.peers),
        "down" => a.down.cmp(&b.down),
        "up" => a.up.cmp(&b.up),
        "ratio" => a.ratio.total_cmp(&b.ratio),
        "eta" => a.eta.cmp(&b.eta),
        "added" => a.added.cmp(&b.added),
        // Queued first, in queue order; the rest after.
        "queue" => {
            let place = |t: &Torrent| {
                if t.queue > 0 {
                    t.queue
                } else {
                    i64::MAX
                }
            };
            place(a).cmp(&place(b))
        },
        _ => Ordering::Equal,
    }
}

pub(crate) fn same_order(a: &Torrent, b: &Torrent, key: &str) -> bool {
    a.name == b.name
        && (key != "tracker" || a.tracker == b.tracker)
        && compare(a, b, key) == Ordering::Equal
}

/// Sort indices once. A speed delta need not sort a library ordered by name.
pub(crate) fn order(all: &[Torrent], key: &str, descending: bool) -> Vec<usize> {
    let keys: Vec<_> = all
        .iter()
        .map(|t| {
            (
                t.name.to_lowercase(),
                if key == "tracker" {
                    format::tracker_name(&t.tracker)
                } else {
                    String::new()
                },
            )
        })
        .collect();
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|&i, &j| {
        let primary = match key {
            "name" => keys[i].0.cmp(&keys[j].0),
            "tracker" => keys[i].1.cmp(&keys[j].1),
            _ => compare(&all[i], &all[j], key),
        };
        (if descending {
            primary.reverse()
        } else {
            primary
        })
        .then_with(|| keys[i].0.cmp(&keys[j].0))
    });
    order
}

/// The immutable, displayable part of a row. Never include announce URLs.
pub(crate) fn row(t: &Torrent) -> moonframe_core::Data {
    use moonframe_core::Data;
    let (label, icon, tone) = t.look();
    Data::map([
        ("id", t.hash.clone().into()),
        ("name", t.name.clone().into()),
        ("size", format::size(t.size).into()),
        ("progress", t.progress.into()),
        (
            "percent",
            format!("{:.0}%", (t.progress * 100.0).floor()).into(),
        ),
        ("status", label.into()),
        ("icon", icon.into()),
        ("tone", tone.into()),
        ("tracker", format::tracker_name(&t.tracker).into()),
        (
            "seeds",
            format!("{} ({})", t.seeds, t.seeds_total.max(0)).into(),
        ),
        (
            "peers",
            format!("{} ({})", t.peers, t.peers_total.max(0)).into(),
        ),
        ("down", format::speed(t.down).into()),
        ("up", format::speed(t.up).into()),
        ("ratio", format::ratio(t.ratio).into()),
        (
            "eta",
            if t.progress < 1.0 {
                format::eta(t.eta)
            } else {
                String::new()
            }
            .into(),
        ),
        ("category", t.category.clone().into()),
        ("tags", t.tags.clone().into()),
        ("private", (t.private == Some(true)).into()),
        ("seeded", format::duration(t.seeding_time).into()),
        (
            "queue",
            if t.queue > 0 {
                t.queue.to_string()
            } else {
                String::new()
            }
            .into(),
        ),
    ])
}

/// The status bar: speeds, free space, DHT, how qBittorrent is connected.
pub(crate) fn status(server: &Map<String, Value>) -> Value {
    let int = |key: &str| server.get(key).and_then(Value::as_i64).unwrap_or(0);
    let text = |key: &str| {
        server
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    json!({
        "down": format::rate(int("dl_info_speed")),
        "up": format::rate(int("up_info_speed")),
        "free": format::size(int("free_space_on_disk")),
        "dht": int("dht_nodes"),
        "problem":server.get("engine_problem"),
        "connection": text("connection_status"),
        "alt_speeds": server.get("use_alt_speed_limits").and_then(Value::as_bool).unwrap_or(false),
        "peers": int("total_peer_connections"),
        "ratio": text("global_ratio"),
    })
}

/// The selected torrent's General tab: label and value pairs.
pub(crate) fn general(torrent: &Torrent, now: i64) -> Value {
    let private = match torrent.private {
        Some(true) => "Yes · DHT, PeX and LSD off",
        Some(false) => "No",
        None => "Unknown",
    };
    let mut rows = vec![
        ("Size", format::size(torrent.size)),
        ("Progress", format!("{:.1}%", torrent.progress * 100.0)),
        (
            "Ratio",
            format!(
                "{} · {} up, {} down",
                format::ratio(torrent.ratio),
                format::size(torrent.uploaded),
                format::size(torrent.downloaded)
            ),
        ),
        ("Seeding time", format::duration(torrent.seeding_time)),
        ("Private", private.to_owned()),
        (
            "Category",
            if torrent.category.is_empty() {
                "—".to_owned()
            } else {
                torrent.category.clone()
            },
        ),
        ("Save path", torrent.save_path.clone()),
        ("Added", format::ago(torrent.added, now)),
    ];
    let completed = format::ago(torrent.completed, now);
    if !completed.is_empty() {
        rows.push(("Completed", completed));
    }
    rows.push(("Info hash", torrent.hash.clone()));
    Value::Array(
        rows.into_iter()
            .map(|(label, value)| json!([label, value]))
            .collect(),
    )
}

/// qBittorrent's `torrents/trackers` as rows, passkeys hidden.
pub(crate) fn tracker_rows(answer: &Value, now: i64) -> Value {
    let rows: Vec<Value> = answer
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .enumerate()
        .map(|(index, tracker)| {
            let url = tracker.get("url").and_then(Value::as_str).unwrap_or("");
            let int = |key: &str| tracker.get(key).and_then(Value::as_i64).unwrap_or(-1);
            let count = |key: &str| {
                let value = int(key);
                if value < 0 {
                    String::new()
                } else {
                    value.to_string()
                }
            };
            let (label, tone) = match int("status") {
                0 => ("Disabled", "neutral"),
                1 => ("Not contacted", "neutral"),
                2 => ("Working", "success"),
                3 => ("Updating", "accent"),
                4 => ("Not working", "danger"),
                5 => ("Error", "danger"),
                6 => ("Unreachable", "warning"),
                _ => ("Unknown", "neutral"),
            };
            let builtin = url.starts_with("** [");
            // The newest qBittorrent tells the next announce per endpoint.
            let next = tracker
                .get("endpoints")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|endpoint| endpoint.get("next_announce").and_then(Value::as_i64))
                .min()
                .map(|at| {
                    if at > now {
                        format::duration(at - now)
                    } else {
                        String::new()
                    }
                })
                .unwrap_or_default();
            // Never the address itself: it holds the passkey.
            json!({
                "id": index + 1,
                "url": if builtin { url.to_owned() } else { format::mask_tracker(url) },
                "status": label,
                "tone": tone,
                "seeds": count("num_seeds"),
                "leeches": count("num_leeches"),
                "downloaded": count("num_downloaded"),
                "next": next,
                "message": tracker.get("msg").and_then(Value::as_str).unwrap_or(""),
                "tier": int("tier"),
            })
        })
        .collect();
    Value::Array(rows)
}

/// qBittorrent's `torrents/files` as rows.
pub(crate) fn file_rows(answer: &Value) -> Value {
    let rows: Vec<Value> = answer
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .enumerate()
        .map(|(index, file)| {
            let name = file.get("name").and_then(Value::as_str).unwrap_or("");
            let progress = file.get("progress").and_then(Value::as_f64).unwrap_or(0.0);
            let priority = match file.get("priority").and_then(Value::as_i64).unwrap_or(1) {
                0 => "Skip",
                6 => "High",
                7 => "Maximum",
                _ => "Normal",
            };
            json!({
                "id": file.get("index").and_then(Value::as_i64).unwrap_or(i64::try_from(index).unwrap_or(0)),
                "name": name,
                "size": format::size(file.get("size").and_then(Value::as_i64).unwrap_or(0)),
                "progress": progress,
                "percent": format!("{:.0}%", (progress * 100.0).floor()),
                "priority": priority,
            })
        })
        .collect();
    Value::Array(rows)
}

/// qBittorrent's `sync/torrentPeers` as rows, fastest first.
pub(crate) fn peer_rows(answer: &Value) -> Value {
    let mut peers: Vec<&Map<String, Value>> = answer
        .get("peers")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|peers| peers.values())
        .filter_map(Value::as_object)
        .collect();
    let speed = |peer: &Map<String, Value>| {
        peer.get("dl_speed").and_then(Value::as_i64).unwrap_or(0)
            + peer.get("up_speed").and_then(Value::as_i64).unwrap_or(0)
    };
    peers.sort_by_key(|peer| std::cmp::Reverse(speed(peer)));
    let rows: Vec<Value> = peers
        .into_iter()
        .map(|peer| {
            let text = |key: &str| peer.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
            let ip = text("ip");
            let port = peer.get("port").and_then(Value::as_i64).unwrap_or(0);
            let progress = peer.get("progress").and_then(Value::as_f64).unwrap_or(0.0);
            json!({
                "id": format!("{ip}:{port}"),
                "address": if ip.contains(':') { format!("[{ip}]:{port}") } else { format!("{ip}:{port}") },
                "client": text("client"),
                "country": text("country_code").to_uppercase(),
                "connection": text("connection"),
                "flags": text("flags"),
                "progress": progress,
                "percent": format!("{:.0}%", (progress * 100.0).floor()),
                "down": format::speed(peer.get("dl_speed").and_then(Value::as_i64).unwrap_or(0)),
                "up": format::speed(peer.get("up_speed").and_then(Value::as_i64).unwrap_or(0)),
            })
        })
        .collect();
    Value::Array(rows)
}
