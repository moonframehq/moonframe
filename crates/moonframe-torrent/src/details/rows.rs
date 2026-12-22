//! The details pane's tabs as rows, from what the Web API answers:
//! General with `torrents/properties`, Peers, Pieces as run-length bars,
//! and HTTP sources.

use {
    crate::{format, model::Torrent, view},
    serde_json::{Map, Value, json},
};

/// How many cells a pieces bar is cut into, at most: about one a pixel at
/// the width the pane draws it, so a 100,000-piece torrent sends no more
/// than a small one.
pub(crate) const CELLS: usize = 600;

/// qBittorrent's peer flags, as its legend says them.
const FLAGS: &[(char, &str)] = &[
    ('D', "downloading from them"),
    ('d', "we want to download, they refuse"),
    ('U', "uploading to them"),
    ('u', "they want to download, we refuse"),
    ('K', "they unchoked us, we are not interested"),
    ('?', "we unchoked them, they are not interested"),
    ('O', "optimistic unchoke"),
    ('S', "snubbed"),
    ('I', "incoming connection"),
    ('E', "RC4 encryption"),
    ('e', "obfuscated handshake"),
    ('H', "found by DHT"),
    ('X', "found by peer exchange"),
    ('L', "found by local discovery"),
    ('P', "μTP"),
];

/// What the letters of `flags` mean, one a line.
pub(crate) fn flag_legend(flags: &str) -> String {
    flags
        .chars()
        .filter_map(|c| FLAGS.iter().find(|(f, _)| *f == c))
        .map(|(f, meaning)| format!("{f}  {meaning}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn int(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(-1)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The General tab: what the list knows of the torrent, then what
/// `torrents/properties` adds. qBittorrent says -1 for what it does not
/// know; those rows are left out.
pub(crate) fn general(torrent: &Torrent, properties: &Value, availability: f64, now: i64) -> Value {
    let mut rows = match view::general(torrent, now) {
        Value::Array(rows) => rows,
        _ => Vec::new(),
    };
    let mut push = |label: &str, value: String| {
        if !value.is_empty() {
            rows.push(json!([label, value]));
        }
    };
    let active = int(properties, "time_elapsed");
    if active >= 0 {
        push("Time active", format::duration(active));
    }
    let (pieces, size, have) = (
        int(properties, "pieces_num"),
        int(properties, "piece_size"),
        int(properties, "pieces_have"),
    );
    if pieces > 0 {
        push(
            "Pieces",
            format!("{pieces} × {} (have {})", format::size(size), have.max(0)),
        );
    }
    if availability >= 0.0 {
        push("Availability", format!("{availability:.3}"));
    }
    let connections = int(properties, "nb_connections");
    if connections >= 0 {
        let limit = int(properties, "nb_connections_limit");
        push(
            "Connections",
            if limit > 0 && limit < 1 << 24 {
                format!("{connections} of {limit}")
            } else {
                connections.to_string()
            },
        );
    }
    let wasted = int(properties, "total_wasted");
    if wasted >= 0 {
        push("Wasted", format::size(wasted));
    }
    let created = int(properties, "creation_date");
    if created > 0 {
        push("Created", format::ago(created, now));
    }
    push("Created by", text(properties, "created_by").to_owned());
    push("Comment", text(properties, "comment").to_owned());
    // view::general ends with the info hash: say which one it is.
    let v1 = text(properties, "infohash_v1");
    let v2 = text(properties, "infohash_v2");
    if !v1.is_empty() || !v2.is_empty() {
        push(
            "Info hash v1",
            if v1.is_empty() {
                "—".to_owned()
            } else {
                v1.to_owned()
            },
        );
        push(
            "Info hash v2",
            if v2.is_empty() {
                "—".to_owned()
            } else {
                v2.to_owned()
            },
        );
    }
    if !v1.is_empty() || !v2.is_empty() {
        rows.retain(|row| row[0] != "Info hash");
    }
    Value::Array(rows)
}

/// `sync/torrentPeers` as rows, fastest first.
pub(crate) fn peers(answer: &Value) -> Value {
    let mut peers: Vec<&Map<String, Value>> = answer
        .get("peers")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|peers| peers.values())
        .filter_map(Value::as_object)
        .collect();
    let number =
        |peer: &Map<String, Value>, key: &str| peer.get(key).and_then(Value::as_i64).unwrap_or(0);
    peers
        .sort_by_key(|peer| std::cmp::Reverse(number(peer, "dl_speed") + number(peer, "up_speed")));
    peers
        .into_iter()
        .map(|peer| {
            let word = |key: &str| peer.get(key).and_then(Value::as_str).unwrap_or("");
            let fraction = |key: &str| peer.get(key).and_then(Value::as_f64).unwrap_or(0.0);
            let ip = word("ip");
            let port = number(peer, "port");
            let flags = word("flags").replace(' ', "");
            // qBittorrent says it in the flags; the native engine also aside.
            let encryption = match word("encryption") {
                "" if flags.contains('E') => "RC4",
                "" if flags.contains('e') => "Header",
                other => other,
            };
            let connection = match word("connection") {
                "" if flags.contains('P') => "μTP",
                "" => "BT",
                other => other,
            };
            let progress = fraction("progress");
            json!({
                "id": format!("{ip}:{port}"),
                "address": if ip.contains(':') { format!("[{ip}]:{port}") } else { format!("{ip}:{port}") },
                "client": word("client"),
                "flags": flags,
                "legend": flag_legend(&flags),
                "connection": connection,
                "encryption": if encryption.is_empty() { "—" } else { encryption },
                "progress": progress,
                "percent": format!("{:.0}%", (progress * 100.0).floor()),
                "relevance": format!("{:.0}%", (fraction("relevance") * 100.0).round()),
                "down": format::speed(number(peer, "dl_speed")),
                "up": format::speed(number(peer, "up_speed")),
                "downloaded": format::size(number(peer, "downloaded")),
                "uploaded": format::size(number(peer, "uploaded")),
            })
        })
        .collect()
}

/// Runs of one class over `0..1`: `{ from, to, kind }`, neighbours of the
/// same kind merged. `classify` names the cell made of pieces `a..b`.
fn runs(count: usize, mut classify: impl FnMut(usize, usize) -> &'static str) -> Value {
    let cells = count.min(CELLS);
    let mut out: Vec<(usize, usize, &str)> = Vec::new();
    for cell in 0..cells {
        let (a, b) = (cell * count / cells, (cell + 1) * count / cells);
        let kind = classify(a, b);
        match out.last_mut() {
            Some(last) if last.2 == kind => last.1 = cell + 1,
            _ => out.push((cell, cell + 1, kind)),
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let at = |cell: usize| (cell as f64 / cells as f64 * 10_000.0).round() / 10_000.0;
    out.into_iter()
        .map(|(a, b, kind)| json!({ "from": at(a), "to": at(b), "kind": kind }))
        .collect()
}

/// The Pieces tab: the bar of what we have (`have`, `partial`,
/// `downloading`, `missing`), and, when the engine tells it piece by
/// piece, of how many connected peers have each (`none`, `one`, `few`,
/// `many`).
pub(crate) fn pieces(
    states: &Value,
    availability: &Value,
    properties: &Value,
    copies: f64,
) -> Value {
    let states: Vec<u8> = states
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| u8::try_from(s.as_u64().unwrap_or(0)).unwrap_or(0))
        .collect();
    let count = |wanted: u8| states.iter().filter(|s| **s == wanted).count();
    let bar = runs(states.len(), |a, b| {
        let cell = &states[a..b];
        if cell.contains(&1) {
            "downloading"
        } else if cell.iter().all(|s| *s == 2) {
            "have"
        } else if cell.contains(&2) {
            "partial"
        } else {
            "missing"
        }
    });
    let counts: Vec<i64> = availability
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| c.as_i64().unwrap_or(0))
        .collect();
    let spread = if counts.is_empty() {
        Value::Null
    } else {
        runs(counts.len(), |a, b| {
            match counts[a..b].iter().min().copied().unwrap_or(0) {
                ..=0 => "none",
                1 => "one",
                2..=4 => "few",
                _ => "many",
            }
        })
    };
    let size = int(properties, "piece_size");
    json!({
        "bar": bar,
        "availability": spread,
        "pieces": states.len(),
        "have": count(2),
        "downloading": count(1),
        "missing": count(0),
        "piece_size": if size > 0 { format::size(size) } else { String::new() },
        "copies": if copies >= 0.0 { format!("{copies:.3}") } else { String::new() },
    })
}

/// `torrents/webseeds` as rows.
pub(crate) fn sources(answer: &Value) -> Value {
    answer
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|seed| seed.get("url").and_then(Value::as_str))
        .map(|url| json!({ "id": url, "url": url }))
        .collect()
}
