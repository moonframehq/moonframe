//! What the mods get as `app.torrent`, built from the engine's torrents and
//! the user's choices (filter, search, sort, selection). Every string is
//! formatted here, so a view only lays it out.

use {
    crate::{
        format,
        model::{STATUSES, Torrent},
        search::Search,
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

/// The filter and the search, read once for a pass over the list.
pub(crate) struct Filter<'a> {
    data: &'a Maindata,
    choice: &'a Choice,
    search: Search,
}

impl<'a> Filter<'a> {
    pub(crate) fn new(data: &'a Maindata, choice: &'a Choice) -> Self {
        Self {
            data,
            choice,
            search: Search::new(&choice.query, data, crate::now()),
        }
    }

    /// Whether `torrent` passes the filter and the search.
    pub(crate) fn shows(&self, torrent: &Torrent) -> bool {
        in_filter(
            self.data,
            &self.choice.filter_kind,
            &self.choice.filter_id,
            torrent,
        ) && (self.search.is_empty() || self.search.matches(torrent))
    }
}

/// Whether `torrent` is in the sidebar's filter `kind` `id`.
pub(crate) fn in_filter(data: &Maindata, kind: &str, id: &str, torrent: &Torrent) -> bool {
    match kind {
        "category" => torrent.category == id,
        "tag" if id.is_empty() => torrent.tags.is_empty(),
        "tag" => torrent.tags.iter().any(|tag| tag == id),
        "tracker" => {
            let mut urls = data
                .trackers
                .iter()
                .filter(|(_, hashes)| hashes.contains(&torrent.hash))
                .map(|(url, _)| url);
            if id.is_empty() {
                urls.next().is_none()
            } else {
                urls.any(|url| format::tracker_name(url) == id)
            }
        },
        _ => torrent.in_status(id),
    }
}

fn compare(a: &Torrent, b: &Torrent, key: &str) -> Ordering {
    match key {
        "name" => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        "tracker" => format::tracker_name(&a.tracker).cmp(&format::tracker_name(&b.tracker)),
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
        "completed" => a.completed.cmp(&b.completed),
        "seeded" => a.seeding_time.cmp(&b.seeding_time),
        "category" => a.category.cmp(&b.category),
        "tags" => a.tags.cmp(&b.tags),
        "save_path" => a.save_path.cmp(&b.save_path),
        // Queued first, in their places; the rest after.
        "queue" => (a.queue == 0, a.queue).cmp(&(b.queue == 0, b.queue)),
        "availability" => a.availability.total_cmp(&b.availability),
        "ratio_limit" => a.ratio_limit.total_cmp(&b.ratio_limit),
        "uploaded" => a.uploaded.cmp(&b.uploaded),
        "downloaded" => a.downloaded.cmp(&b.downloaded),
        _ => Ordering::Equal,
    }
}

/// A sort: the column and whether it runs the other way.
pub(crate) type Sort<'a> = (&'a str, bool);

/// Whether the change from `a` to `b` leaves it in the same place.
pub(crate) fn same_order(a: &Torrent, b: &Torrent, keys: &[&str]) -> bool {
    a.name == b.name
        && keys.iter().all(|key| {
            (*key != "tracker" || a.tracker == b.tracker) && compare(a, b, key) == Ordering::Equal
        })
}

/// Sort indices once. A speed delta need not sort a library ordered by
/// name. `then` breaks ties before the name does.
pub(crate) fn order(
    all: &[Torrent],
    (key, descending): Sort<'_>,
    then: Option<Sort<'_>>,
) -> Vec<usize> {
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
    let way = |order: Ordering, descending: bool| {
        if descending {
            order.reverse()
        } else {
            order
        }
    };
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|&i, &j| {
        let primary = match key {
            "name" => keys[i].0.cmp(&keys[j].0),
            "tracker" => keys[i].1.cmp(&keys[j].1),
            _ => compare(&all[i], &all[j], key),
        };
        way(primary, descending)
            .then_with(|| {
                then.map_or(Ordering::Equal, |(key, descending)| {
                    way(compare(&all[i], &all[j], key), descending)
                })
            })
            .then_with(|| keys[i].0.cmp(&keys[j].0))
    });
    order
}

/// The immutable, displayable part of a row. Never include announce URLs.
#[cfg(test)]
pub(crate) fn row(t: &Torrent) -> moonframe_core::Data {
    row_after(t, None)
}

/// A row, reusing `before`'s dates (the torrent and cells it last had)
/// when they did not change: a speed tick reformats no local time.
pub(crate) fn row_after(
    t: &Torrent,
    before: Option<(&Torrent, &moonframe_core::Data)>,
) -> moonframe_core::Data {
    use moonframe_core::Data;
    let date = |key: &str, at: i64, was: Option<i64>| -> Data {
        before
            .filter(|_| was == Some(at))
            .and_then(|(_, cells)| cells.get(key).cloned())
            .unwrap_or_else(|| format::date(at).into())
    };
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
            "added",
            date("added", t.added, before.map(|(b, _)| b.added)),
        ),
        (
            "completed",
            date("completed", t.completed, before.map(|(b, _)| b.completed)),
        ),
        ("save_path", t.save_path.clone().into()),
        (
            "queue",
            if t.queue > 0 {
                t.queue.to_string()
            } else {
                String::new()
            }
            .into(),
        ),
        (
            "availability",
            if t.availability < 0.0 {
                String::new()
            } else {
                format!("{:.2}", t.availability)
            }
            .into(),
        ),
        (
            "ratio_limit",
            match t.ratio_limit {
                limit if limit <= -3.0 => String::new(),
                limit if limit <= -2.0 => "Global".to_owned(),
                limit if limit < 0.0 => "None".to_owned(),
                limit => format::ratio(limit),
            }
            .into(),
        ),
        ("uploaded", format::size(t.uploaded).into()),
        ("downloaded", format::size(t.downloaded).into()),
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
