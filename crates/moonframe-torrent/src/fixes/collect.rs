//! Finding the problems in what the provider already knows. Each function
//! is pure: it reads the torrents, the server state or a report and returns
//! issues, so the rules are tested without an engine.
//!
//! Buttons that act on torrents name their issue (`fix_reannounce = id`,
//! `fix_recheck = id`), never the torrents: the provider keeps the hashes,
//! so an issue about ten thousand torrents still publishes a few values.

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
/// Below this much free space the disk is nearly full, and below the
/// second, full.
const LOW_SPACE: i64 = 5 * 1024 * 1024 * 1024;
const NO_SPACE: i64 = 1024 * 1024 * 1024;

fn button(label: &str, msg: Value) -> Value {
    json!({ "label": label, "action": { "msg": msg } })
}

fn announce(id: &str) -> Value {
    button("Announce again", json!({ "fix_reannounce": id }))
}

fn recheck(id: &str) -> Value {
    button("Check again", json!({ "fix_recheck": id }))
}

fn show(hash: &str) -> Value {
    button("Show", json!({ "focus": hash }))
}

/// Tracker errors and warnings. The engines flag a torrent, not one of its
/// trackers, so torrents are grouped by the trackers they announce to: a
/// tracker that is down shows once however many torrents it carries, and a
/// working tracker is never named alone as the one failing.
pub(super) fn trackers(data: &Maindata, torrents: &[Torrent]) -> Vec<Issue> {
    let failing: BTreeMap<&str, &Torrent> = torrents
        .iter()
        .filter(|t| t.tracker_error || t.tracker_warning)
        .map(|t| (t.hash.as_str(), t))
        .collect();
    if failing.is_empty() {
        return Vec::new();
    }
    let mut hosts: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (url, hashes) in &data.trackers {
        for hash in hashes {
            if let Some((hash, _)) = failing.get_key_value(hash.as_str()) {
                hosts
                    .entry(hash)
                    .or_default()
                    .insert(format::tracker_name(url));
            }
        }
    }
    let mut groups: BTreeMap<Vec<String>, Vec<&Torrent>> = BTreeMap::new();
    for (hash, torrent) in &failing {
        let names = match hosts.remove(hash) {
            Some(names) => names.into_iter().collect(),
            // Its tracker list has not come yet.
            None if !torrent.tracker.is_empty() => vec![format::tracker_name(&torrent.tracker)],
            None => Vec::new(),
        };
        groups.entry(names).or_default().push(torrent);
    }
    groups
        .into_iter()
        .map(|(names, torrents)| {
            let errors = torrents.iter().any(|t| t.tracker_error);
            let id = format!("tracker:{}", names.join(","));
            let on = match names.as_slice() {
                [] => "its trackers".to_owned(),
                [one] => one.clone(),
                [first, rest @ ..] => format!("{first} and {} more", rest.len()),
            };
            let (level, signature, title) = if errors {
                ("error", "error", format!("A tracker error on {on}"))
            } else {
                ("warning", "warning", format!("A tracker warning on {on}"))
            };
            let detail = match torrents.as_slice() {
                [one] => format!(
                    "{}: one of its trackers did not take the announce",
                    one.name
                ),
                _ => format!(
                    "{} torrents: one of their trackers did not take the announce",
                    torrents.len()
                ),
            };
            let shown = match torrents.as_slice() {
                [one] => show(&one.hash),
                _ => button(
                    "Show",
                    json!({
                        "page": "torrents",
                        "query": "",
                        "filter": { "kind": "status", "id": "tracker-error" },
                    }),
                ),
            };
            Issue {
                actions: vec![announce(&id), shown],
                id,
                signature: signature.to_owned(),
                level,
                icon: "triangle-alert",
                title,
                detail,
                hashes: torrents.iter().map(|t| t.hash.clone()).collect(),
            }
        })
        .collect()
}

/// Torrents the engine itself says are in error: files missing or
/// unreadable.
pub(super) fn errors(torrents: &[Torrent]) -> Vec<Issue> {
    torrents
        .iter()
        .filter(|t| t.activity() == Activity::Error)
        .map(|t| {
            let id = format!("error:{}", t.hash);
            let (signature, detail) = if t.state == "missingFiles" {
                ("missing", "The engine cannot find its files")
            } else {
                ("error", "The engine stopped it with an error")
            };
            Issue {
                actions: vec![recheck(&id), show(&t.hash)],
                id,
                signature: signature.to_owned(),
                level: "error",
                icon: "file-x",
                title: t.name.clone(),
                detail: detail.to_owned(),
                hashes: vec![t.hash.clone()],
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
        match activity {
            Activity::Stalled if elapsed >= STALLED => {
                let id = format!("stalled:{}", torrent.hash);
                out.push(Issue {
                    actions: vec![announce(&id), show(&torrent.hash)],
                    id,
                    signature: String::new(),
                    level: "warning",
                    icon: "clock",
                    title: torrent.name.clone(),
                    detail: format!("Stalled with no seeds for {}", format::duration(seconds)),
                    hashes: vec![torrent.hash.clone()],
                });
            },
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
                actions: vec![show(&torrent.hash)],
                hashes: vec![torrent.hash.clone()],
            }),
            _ => {},
        }
    }
    out
}

/// Missing files and size changes the last library scan found, one issue
/// a torrent still there. Checking one again takes it off the report: what
/// the check finds the engine then says itself ([`errors`]).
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
            let id = format!("files:{hash}");
            Issue {
                actions: vec![recheck(&id), show(hash)],
                id,
                signature: counts.clone(),
                level: "error",
                icon: "file-x",
                title: name,
                detail: format!("{counts} · {first}"),
                hashes: vec![hash.to_owned()],
            }
        })
        .collect()
}

/// The default download disk nearly full or full. Both engines measure that
/// disk alone (`free_space_on_disk`), so only its space is judged: what
/// other folders need is on disks not measured.
pub(super) fn disk(server: &Map<String, Value>, local: bool) -> Option<Issue> {
    let free = server.get("free_space_on_disk")?.as_i64()?;
    let (level, signature, title) = if !(0..LOW_SPACE).contains(&free) {
        return None;
    } else if free < NO_SPACE {
        ("error", "full", "The download disk is full")
    } else {
        ("warning", "low", "The download disk is nearly full")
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
        title: title.to_owned(),
        detail: format!("{} free in the default download folder", format::size(free)),
        actions,
        hashes: Vec::new(),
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
        hashes: Vec::new(),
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
        hashes: Vec::new(),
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
        hashes: Vec::new(),
    }
}
