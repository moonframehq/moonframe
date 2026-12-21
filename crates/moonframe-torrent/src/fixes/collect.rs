//! Finding the problems in what the provider already knows. Each function
//! is pure: it reads the torrents, the server state or a report and returns
//! issues, so the rules are tested without an engine.

use {
    super::Issue,
    crate::{
        format,
        model::{Activity, Torrent},
        sync::Maindata,
    },
    serde_json::{Map, Value, json},
    std::{
        collections::{BTreeMap, BTreeSet},
        time::{Duration, Instant},
    },
};

/// How long a download may sit stalled with no seeds before it shows.
pub(super) const STALLED: Duration = Duration::from_secs(30 * 60);
/// How long a magnet may wait for its metadata before it shows.
pub(super) const METADATA: Duration = Duration::from_secs(10 * 60);
/// Below this much free space the disk is nearly full.
const LOW_SPACE: i64 = 5 * 1024 * 1024 * 1024;

fn provider(msg: Value) -> Value {
    json!({ "msg": msg })
}

fn button(label: &str, msg: Value) -> Value {
    json!({ "label": label, "action": provider(msg) })
}

/// Tracker errors and warnings, one issue a tracker host, so a tracker that
/// is down shows once however many torrents it carries.
pub(super) fn trackers(data: &Maindata, torrents: &[Torrent]) -> Vec<Issue> {
    let failing: BTreeMap<&str, &Torrent> = torrents
        .iter()
        .filter(|t| t.tracker_error || t.tracker_warning)
        .map(|t| (t.hash.as_str(), t))
        .collect();
    if failing.is_empty() {
        return Vec::new();
    }
    let mut hosts: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    let mut placed = BTreeSet::new();
    for (url, hashes) in &data.trackers {
        for hash in hashes {
            if let Some((hash, _)) = failing.get_key_value(hash.as_str()) {
                hosts
                    .entry(format::tracker_name(url))
                    .or_default()
                    .insert(hash);
                placed.insert(*hash);
            }
        }
    }
    // A torrent whose tracker list the engine did not send yet still shows.
    for (hash, torrent) in &failing {
        if !placed.contains(hash) {
            let host = if torrent.tracker.is_empty() {
                String::new()
            } else {
                format::tracker_name(&torrent.tracker)
            };
            hosts.entry(host).or_default().insert(hash);
        }
    }
    hosts
        .into_iter()
        .map(|(host, hashes)| {
            let errors = hashes.iter().filter(|h| failing[*h].tracker_error).count();
            let count = hashes.len();
            let name = if host.is_empty() {
                "A tracker"
            } else {
                &host
            };
            let torrents = if count == 1 {
                failing[hashes.iter().next().copied().unwrap_or_default()]
                    .name
                    .clone()
            } else {
                format!("{count} torrents")
            };
            let (level, title, signature) = if errors > 0 {
                ("error", format!("{name} answers with an error"), "error")
            } else {
                (
                    "warning",
                    format!("{name} answers with a warning"),
                    "warning",
                )
            };
            let list: Vec<&str> = hashes.into_iter().collect();
            Issue {
                id: format!("tracker:{host}"),
                signature: signature.to_owned(),
                level,
                icon: "triangle-alert",
                title,
                detail: format!("{torrents} not announcing cleanly"),
                actions: vec![
                    button("Announce again", json!({ "reannounce": list })),
                    button(
                        "Show",
                        json!({ "page": "torrents", "filter": { "kind": "tracker", "id": host } }),
                    ),
                ],
            }
        })
        .collect()
}

/// Remember since when each download has been stalled with no seeds, or
/// waiting for its metadata; forget those that moved on.
pub(super) fn track(since: &mut BTreeMap<String, (Activity, Instant)>, torrents: &[Torrent]) {
    let now = Instant::now();
    let mut current = BTreeMap::new();
    for torrent in torrents {
        let activity = torrent.activity();
        let waiting = match activity {
            Activity::Stalled => torrent.seeds == 0 && torrent.seeds_total <= 0,
            Activity::Metadata => true,
            _ => false,
        };
        if waiting {
            let at = match since.get(&torrent.hash) {
                Some((was, at)) if *was == activity => *at,
                _ => now,
            };
            current.insert(torrent.hash.clone(), (activity, at));
        }
    }
    *since = current;
}

/// The downloads stalled or waiting for metadata for long.
pub(super) fn waiting(
    since: &BTreeMap<String, (Activity, Instant)>,
    torrents: &[Torrent],
) -> Vec<Issue> {
    let mut out = Vec::new();
    for torrent in torrents {
        let Some((activity, at)) = since.get(&torrent.hash) else {
            continue;
        };
        let elapsed = at.elapsed();
        let seconds = i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX);
        let show = button("Show", json!({ "focus": torrent.hash }));
        match activity {
            Activity::Stalled if elapsed >= STALLED => out.push(Issue {
                id: format!("stalled:{}", torrent.hash),
                signature: String::new(),
                level: "warning",
                icon: "clock",
                title: torrent.name.clone(),
                detail: format!("Stalled with no seeds for {}", format::duration(seconds)),
                actions: vec![
                    button("Announce again", json!({ "reannounce": [torrent.hash] })),
                    show,
                ],
            }),
            Activity::Metadata if elapsed >= METADATA => out.push(Issue {
                id: format!("metadata:{}", torrent.hash),
                signature: String::new(),
                level: "warning",
                icon: "magnet",
                title: torrent.name.clone(),
                detail: format!(
                    "No metadata after {}: no peer has sent it",
                    format::duration(seconds)
                ),
                actions: vec![show],
            }),
            _ => {},
        }
    }
    out
}

/// Missing files and size changes the last library scan found, one issue
/// a torrent still there.
pub(super) fn files(rows: &[Value], data: &Maindata) -> Vec<Issue> {
    let mut by_hash: BTreeMap<&str, (String, BTreeMap<&str, usize>, String)> = BTreeMap::new();
    for row in rows {
        let Some(hash) = row["hash"].as_str() else {
            continue;
        };
        if !data.torrents.contains_key(hash) {
            continue;
        }
        let entry = by_hash.entry(hash).or_insert_with(|| {
            (
                row["name"].as_str().unwrap_or(hash).to_owned(),
                BTreeMap::new(),
                row["detail"].as_str().unwrap_or("").to_owned(),
            )
        });
        *entry
            .1
            .entry(row["label"].as_str().unwrap_or("Problem"))
            .or_default() += 1;
    }
    by_hash
        .into_iter()
        .map(|(hash, (name, labels, first))| {
            let counts: Vec<String> = labels
                .iter()
                .map(|(label, n)| format!("{n} {}", label.to_lowercase()))
                .collect();
            let counts = counts.join(", ");
            Issue {
                id: format!("files:{hash}"),
                signature: counts.clone(),
                level: "error",
                icon: "file-x",
                title: name,
                detail: format!("{counts} · {first}"),
                actions: vec![
                    button("Check again", json!({ "recheck": [hash] })),
                    button("Show", json!({ "focus": hash })),
                ],
            }
        })
        .collect()
}

/// A full disk, or one with less room than the downloads still need.
pub(super) fn disk(
    server: &Map<String, Value>,
    torrents: &[Torrent],
    local: bool,
) -> Option<Issue> {
    let free = server.get("free_space_on_disk")?.as_i64()?;
    if free < 0 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let needed: i64 = torrents
        .iter()
        .filter(|t| t.progress < 1.0 && t.activity() != Activity::Stopped)
        .map(|t| ((t.size as f64) * (1.0 - t.progress)) as i64)
        .sum();
    let (level, title, signature) = if needed > free {
        (
            "error",
            "Not enough room for the downloads".to_owned(),
            "full",
        )
    } else if free < LOW_SPACE {
        ("warning", "The disk is nearly full".to_owned(), "low")
    } else {
        return None;
    };
    let detail = if needed > 0 {
        format!(
            "{} free, {} still to download",
            format::size(free),
            format::size(needed)
        )
    } else {
        format!("{} free", format::size(free))
    };
    let actions = if local {
        vec![button(
            "Open the folder",
            json!({ "fix_open_folder": true }),
        )]
    } else {
        Vec::new()
    };
    Some(Issue {
        id: "disk".to_owned(),
        signature: signature.to_owned(),
        level,
        icon: "hard-drive",
        title,
        detail,
        actions,
    })
}

/// The VPN guard holding torrents stopped.
pub(super) fn vpn(state: &str) -> Issue {
    let detail = match state {
        "leak" => "A leak was found: torrents stay stopped",
        "binding" => "Binding to the VPN: torrents start once it is up",
        _ => "The VPN is down: torrents stay stopped until it is back",
    };
    Issue {
        id: "vpn".to_owned(),
        signature: state.to_owned(),
        level: "error",
        icon: "shield",
        title: "The VPN guard holds the torrents".to_owned(),
        detail: detail.to_owned(),
        actions: vec![json!({
            "label": "VPN & Privacy",
            "action": { "msg": "vpn-open", "to": "statusbar" },
        })],
    }
}

/// An engine that does not answer.
pub(super) fn engine(name: &str, error: &str) -> Issue {
    Issue {
        id: "engine".to_owned(),
        signature: String::new(),
        level: "error",
        icon: "server",
        title: format!("{name} does not answer"),
        detail: format::mask_addresses(error),
        actions: vec![button("Reconnect", json!({ "reconnect": true }))],
    }
}

/// The feeds whose last fetch failed, from `rss/items?withData=true`.
pub(super) fn feeds(items: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    walk(items, "", &mut out);
    out
}

fn walk(items: &Value, prefix: &str, out: &mut Vec<(String, String)>) {
    for (name, item) in items.as_object().into_iter().flatten() {
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}\\{name}")
        };
        if item.get("url").is_some() {
            if item.get("hasError").and_then(Value::as_bool) == Some(true) {
                let title = item
                    .get("title")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                    .unwrap_or(name);
                out.push((path, title.to_owned()));
            }
        } else {
            walk(item, &path, out);
        }
    }
}

/// One failing feed.
pub(super) fn feed(path: &str, title: &str) -> Issue {
    Issue {
        id: format!("rss:{path}"),
        signature: String::new(),
        level: "warning",
        icon: "rss",
        title: format!("The feed {title} fails"),
        detail: "Its last refresh did not work".to_owned(),
        actions: vec![button("Open RSS", json!({ "page": "rss" }))],
    }
}
