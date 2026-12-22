//! The details pane's Web API on the native engine: peers in full,
//! properties, piece states, web seeds, adding and banning peers. Banned
//! addresses are kept in `banned.json` beside the store and given to
//! libtorrent's IP filter at start and on each change.

use {
    super::{
        Native,
        routes::{Form, Query},
    },
    crate::{details::endpoint, qbit::Failure, storage::invalid},
    serde_json::{Map, Value, json},
    std::{fs, net::IpAddr, path::PathBuf},
};

impl Native {
    fn banned_file(&self) -> PathBuf {
        self.file.with_file_name("banned.json")
    }

    fn banned(&self) -> Vec<String> {
        fs::read(self.banned_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok())
            .unwrap_or_default()
    }

    /// Give libtorrent the banned addresses kept from before.
    pub(super) fn restore_bans(&mut self) {
        let banned = self.banned();
        if !banned.is_empty() {
            self.engine.set_banned(&banned);
        }
    }

    fn private(&self, hash: &str) -> bool {
        self.engine
            .statuses()
            .iter()
            .any(|s| s.hash.eq_ignore_ascii_case(hash) && s.is_private)
    }
}

/// `sync/torrentPeers`, every field qBittorrent gives but the country.
pub(super) fn peers(native: &mut Native, query: &Query) -> Result<Value, Failure> {
    let peers: Map<String, Value> = native
        .engine
        .peer_details(&query.param("hash"))
        .into_iter()
        .map(|p| {
            let key = format!("{}:{}", p.ip, p.port);
            let value = json!({
                "ip": p.ip, "port": p.port, "client": p.client, "progress": p.progress,
                "dl_speed": p.down, "up_speed": p.up, "downloaded": p.downloaded,
                "uploaded": p.uploaded, "flags": p.flags, "connection": p.connection,
                "encryption": p.encryption, "relevance": p.relevance, "country_code": "",
            });
            (key, value)
        })
        .collect();
    Ok(json!({ "peers": peers, "full_update": true }))
}

/// `torrents/properties`.
pub(super) fn properties(native: &mut Native, query: &Query) -> Result<Value, Failure> {
    let hash = query.param("hash");
    let data = native.maindata(None);
    let fields = data
        .pointer(&format!("/torrents/{hash}"))
        .cloned()
        .ok_or(Failure::Status(404))?;
    let d = native.engine.torrent_details(&hash);
    Ok(json!({
        "save_path": fields["save_path"],
        "total_size": fields["total_size"],
        "seeding_time": fields["seeding_time"],
        "total_uploaded": fields["uploaded"],
        "total_downloaded": fields["downloaded"],
        "share_ratio": fields["ratio"],
        "addition_date": fields["added_on"],
        "completion_date": fields["completion_on"],
        "is_private": fields["private"],
        "pieces_num": d.pieces,
        "piece_size": d.piece_size,
        "pieces_have": d.pieces_have,
        "created_by": d.created_by,
        "comment": d.comment,
        "creation_date": if d.created > 0 { d.created } else { -1 },
        "total_wasted": d.wasted,
        "nb_connections": d.connections,
        "nb_connections_limit": d.connections_limit,
        "time_elapsed": d.active_seconds,
        "last_seen": d.last_complete,
        "availability": d.availability,
        "infohash_v1": d.info_hash_v1,
        "infohash_v2": d.info_hash_v2,
    }))
}

/// `torrents/pieceStates`: 0 missing, 1 downloading, 2 had.
pub(super) fn piece_states(native: &mut Native, query: &Query) -> Result<Value, Failure> {
    Ok(native.engine.piece_states(&query.param("hash")).into())
}

/// How many connected peers have each piece. Not in qBittorrent's API:
/// the details pane asks and does without when the answer is 404.
pub(super) fn piece_availability(native: &mut Native, query: &Query) -> Result<Value, Failure> {
    Ok(native
        .engine
        .piece_availability(&query.param("hash"))
        .into())
}

/// `torrents/webseeds`.
pub(super) fn web_seeds(native: &mut Native, query: &Query) -> Result<Value, Failure> {
    Ok(native
        .engine
        .web_seeds(&query.param("hash"))
        .into_iter()
        .map(|url| json!({ "url": url }))
        .collect())
}

fn urls(text: &str) -> Vec<String> {
    text.split('|')
        .map(str::trim)
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
        .map(str::to_owned)
        .collect()
}

/// `torrents/addWebSeeds`, `hash` and `urls` (by `|`).
pub(super) fn add_web_seeds(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let hash = form.field("hash").to_ascii_lowercase();
    if native.private(&hash) {
        return Err(invalid("a private torrent takes no web seeds"));
    }
    let urls = urls(&form.field("urls"));
    if urls.is_empty() {
        return Err(Failure::Refused(400, "no web seed address".to_owned()));
    }
    for url in &urls {
        if !native.engine.add_web_seed(&hash, url) {
            return Err(Failure::Status(404));
        }
    }
    Ok(String::new())
}

/// `torrents/removeWebSeeds`, `hash` and `urls` (by `|`).
pub(super) fn remove_web_seeds(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let hash = form.field("hash").to_ascii_lowercase();
    for url in form.field("urls").split('|').filter(|u| !u.is_empty()) {
        if !native.engine.remove_web_seed(&hash, url) {
            return Err(Failure::Status(404));
        }
    }
    Ok(String::new())
}

/// `torrents/editWebSeed`, `hash`, `origUrl` and `newUrl`.
pub(super) fn edit_web_seed(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let hash = form.field("hash").to_ascii_lowercase();
    if native.private(&hash) {
        return Err(invalid("a private torrent takes no web seeds"));
    }
    let Some(new) = urls(&form.field("newUrl")).pop() else {
        return Err(Failure::Refused(400, "not a web seed address".to_owned()));
    };
    let old = form.field("origUrl");
    if !native.engine.web_seeds(&hash).contains(&old) {
        return Err(Failure::Refused(409, "no such web seed".to_owned()));
    }
    native.engine.remove_web_seed(&hash, &old);
    native.engine.add_web_seed(&hash, &new);
    Ok(String::new())
}

/// `torrents/addPeers`, `hashes` and `peers` (by `|`). Private torrents
/// are left out: their peers come from the tracker alone.
pub(super) fn add_peers(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let peers: Vec<(IpAddr, u16)> = form
        .field("peers")
        .split('|')
        .filter_map(endpoint)
        .collect();
    if peers.is_empty() {
        return Err(Failure::Refused(400, "no peer address".to_owned()));
    }
    let mut answer = Map::new();
    for hash in form.hashes.clone() {
        let private = native.private(&hash);
        let added = if private {
            0
        } else {
            peers
                .iter()
                .filter(|(ip, port)| native.engine.connect_peer(&hash, &ip.to_string(), *port))
                .count()
        };
        answer.insert(
            hash,
            json!({ "added": added, "failed": peers.len() - added }),
        );
    }
    Ok(Value::Object(answer).to_string())
}

/// `transfer/banPeers`, `peers` (by `|`, `ip:port`): their addresses are
/// banned for good.
pub(super) fn ban_peers(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let mut banned = native.banned();
    for (ip, _) in form.field("peers").split('|').filter_map(endpoint) {
        let ip = ip.to_string();
        if !banned.contains(&ip) {
            banned.push(ip);
        }
    }
    native.engine.set_banned(&banned);
    let bytes = serde_json::to_vec_pretty(&banned).map_err(|e| Failure::Body(e.to_string()))?;
    fs::write(native.banned_file(), bytes).map_err(|e| invalid(&e.to_string()))?;
    Ok(String::new())
}
