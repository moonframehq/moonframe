//! The details pane beyond Trackers and Files: General with the torrent's
//! properties, Peers in full (ban one, add some), Pieces, HTTP sources and
//! the Journal. Each tab is fetched only while it shows, as the others.
//!
//! Publishes, in `selected` (the open tab's alone):
//!
//! - `general`: `{ label, value }` pairs, with `torrents/properties`
//!   (pieces, connections, wasted, creator, comment, both info hashes)
//! - `peers`: `{ id (ip:port), address, client, flags, legend, connection,
//!   encryption, progress, percent, relevance, down, up, downloaded,
//!   uploaded }`
//! - `pieces`: `{ bar, availability?, pieces, have, downloading, missing,
//!   piece_size, copies }`, each bar runs of `{ from, to (0 to 1), kind }`
//! - `sources`: the web seeds, `{ id, url }` (none for private torrents)
//! - `journal`: `{ id, at, ago, kind, icon, tone, text }`, newest first
//!
//! Actions, from a writer: `ban_peers = { "ip:port", ... }` (their
//! addresses are banned for good); `add_peers = { hash?, peers }` (text,
//! `ip:port` by spaces, commas or lines; refused for private torrents);
//! `web_seed = { hash?, add = urls | edit = { from, to } | remove = url }`.
//! Each done bumps `acted`, for the pane to clear what sent it.

// keep-sorted start
#[cfg(test)]
mod bench;
mod journal;
#[cfg(all(test, feature = "native"))]
mod native_tests;
mod rows;
#[cfg(test)]
mod tests;
// keep-sorted end

use {
    crate::{Provider, model::Torrent, now, qbit::Failure, vpn},
    serde_json::Value,
    std::net::IpAddr,
};
pub(crate) use {journal::Journal, rows::peers as peer_rows};

/// An `ip:port` or `[ip]:port`.
pub(crate) fn endpoint(text: &str) -> Option<(IpAddr, u16)> {
    let (host, port) = text.trim().rsplit_once(':')?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    Some((host.parse().ok()?, port.parse().ok().filter(|p| *p > 0)?))
}

/// Words of `text` split by spaces, commas, `|` or lines.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == '|')
        .filter(|word| !word.is_empty())
}

impl Provider {
    /// Keep the journal: take in what the last sync changed.
    pub(crate) fn keep_journal(&mut self) {
        let Some(client) = &self.client else {
            return;
        };
        if !self.connected {
            return;
        }
        self.journal.open(client.url());
        let held = self.guard.as_ref().is_some_and(vpn::Guard::holds);
        self.journal.observe(&self.data, held, now());
    }

    /// The rows of `tab` for `hash`, when this module draws that tab.
    pub(crate) fn detail_rows(&mut self, hash: &str, tab: &str) -> Result<Option<Value>, Failure> {
        if tab == "journal" {
            return Ok(Some(self.journal.read(hash, now())));
        }
        let fields = self.data.torrents.get(hash).cloned().unwrap_or_default();
        let listed = fields
            .get("availability")
            .and_then(Value::as_f64)
            .unwrap_or(-1.0);
        let Some(client) = &mut self.client else {
            return Ok(None);
        };
        let rows = match tab {
            "general" => {
                let properties = client.get_json(&format!("torrents/properties?hash={hash}"))?;
                let availability = properties
                    .get("availability")
                    .and_then(Value::as_f64)
                    .unwrap_or(listed);
                rows::general(
                    &Torrent::from_qbittorrent(hash, &fields),
                    &properties,
                    availability,
                    now(),
                )
            },
            "peers" => {
                rows::peers(&client.get_json(&format!("sync/torrentPeers?hash={hash}&rid=0"))?)
            },
            "pieces" => {
                let states = client.get_json(&format!("torrents/pieceStates?hash={hash}"))?;
                let properties = client.get_json(&format!("torrents/properties?hash={hash}"))?;
                // qBittorrent tells availability as one number only.
                let spread = if client.name() == "qBittorrent" {
                    Value::Null
                } else {
                    client
                        .get_json(&format!("torrents/pieceAvailability?hash={hash}"))
                        .unwrap_or(Value::Null)
                };
                let copies = properties
                    .get("availability")
                    .and_then(Value::as_f64)
                    .unwrap_or(listed);
                rows::pieces(&states, &spread, &properties, copies)
            },
            "sources" if fields.get("private").and_then(Value::as_bool) == Some(true) => {
                Value::Array(Vec::new())
            },
            "sources" => {
                rows::sources(&client.get_json(&format!("torrents/webseeds?hash={hash}"))?)
            },
            _ => return Ok(None),
        };
        Ok(Some(rows))
    }

    /// The pane's actions (see the module's doc). Returns whether it was
    /// one.
    pub(crate) fn receive_details(&mut self, message: &Value) -> bool {
        let hash = |key: &str| {
            message[key]["hash"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| self.choice.selected.clone())
                .filter(|hash| self.data.torrents.contains_key(hash))
        };
        let result = if let Some(list) = message.get("ban_peers") {
            self.ban(list)
        } else if message.get("add_peers").is_some() {
            let peers = message["add_peers"]["peers"].as_str().unwrap_or("");
            hash("add_peers").map_or_else(no_torrent, |hash| self.add_peers(&hash, peers))
        } else if message.get("web_seed").is_some() {
            hash("web_seed").map_or_else(no_torrent, |hash| {
                self.web_seed(&hash, &message["web_seed"])
            })
        } else {
            return false;
        };
        match result {
            Ok(title) => {
                self.acknowledge(message);
                self.notify("success", title, String::new());
            },
            Err((title, body)) => self.notify("error", title, body),
        }
        self.fetched = None;
        if let Err(failure) = self.fetch_details() {
            tracing::warn!("torrent details: {failure}");
        }
        true
    }

    fn private(&self, hash: &str) -> bool {
        self.data
            .torrents
            .get(hash)
            .and_then(|fields| fields.get("private"))
            .and_then(Value::as_bool)
            == Some(true)
    }

    fn post(&mut self, path: &str, form: &[(&str, &str)]) -> Result<String, Failure> {
        match &mut self.client {
            Some(client) => client.post_form(path, form),
            None => Err(Failure::Network("not connected".to_owned())),
        }
    }

    fn ban(&mut self, list: &Value) -> Outcome {
        let peers: Vec<String> = match list {
            Value::String(one) => vec![one.clone()],
            _ => list
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        };
        let valid: Vec<(IpAddr, u16)> = peers.iter().filter_map(|p| endpoint(p)).collect();
        if valid.is_empty() {
            return Err((
                "Nothing to ban".to_owned(),
                "No peer address was given".to_owned(),
            ));
        }
        let joined = valid
            .iter()
            .map(|(ip, port)| match ip {
                IpAddr::V4(_) => format!("{ip}:{port}"),
                IpAddr::V6(_) => format!("[{ip}]:{port}"),
            })
            .collect::<Vec<_>>()
            .join("|");
        self.post("transfer/banPeers", &[("peers", &joined)])
            .map_err(|f| ("Could not ban the peer".to_owned(), f.to_string()))?;
        let addresses: Vec<String> = valid.iter().map(|(ip, _)| ip.to_string()).collect();
        Ok(format!("Banned {}", addresses.join(", ")))
    }

    fn add_peers(&mut self, hash: &str, text: &str) -> Outcome {
        if self.private(hash) {
            return Err((
                "Peers were not added".to_owned(),
                "A private torrent takes its peers from its tracker alone".to_owned(),
            ));
        }
        let (valid, invalid): (Vec<&str>, Vec<&str>) =
            words(text).partition(|word| endpoint(word).is_some());
        if !invalid.is_empty() || valid.is_empty() {
            return Err((
                "Peers were not added".to_owned(),
                if valid.is_empty() && invalid.is_empty() {
                    "Give addresses as ip:port".to_owned()
                } else {
                    format!("Not an ip:port: {}", invalid.join(", "))
                },
            ));
        }
        let peers = valid.join("|");
        self.post("torrents/addPeers", &[("hashes", hash), ("peers", &peers)])
            .map_err(|f| ("Peers were not added".to_owned(), f.to_string()))?;
        Ok(match valid.len() {
            1 => "Connecting to 1 peer".to_owned(),
            n => format!("Connecting to {n} peers"),
        })
    }

    fn web_seed(&mut self, hash: &str, request: &Value) -> Outcome {
        let failed = |f: Failure| {
            let body = match f {
                // qBittorrent changes web seeds from 5.1 (Web API 2.11.3).
                Failure::Status(404) | Failure::Refused(404, _) => {
                    "This qBittorrent cannot change web seeds: it needs 5.1 or later".to_owned()
                },
                other => other.to_string(),
            };
            ("The web seeds did not change".to_owned(), body)
        };
        if self.private(hash) {
            return Err((
                "The web seeds did not change".to_owned(),
                "A private torrent takes no web seeds".to_owned(),
            ));
        }
        let web = |url: &&str| url.starts_with("http://") || url.starts_with("https://");
        if let Some(text) = request["add"].as_str() {
            let urls: Vec<&str> = words(text).collect();
            if urls.is_empty() || !urls.iter().all(web) {
                return Err((
                    "The web seeds did not change".to_owned(),
                    "Give http:// or https:// addresses".to_owned(),
                ));
            }
            let joined = urls.join("|");
            self.post("torrents/addWebSeeds", &[("hash", hash), ("urls", &joined)])
                .map_err(failed)?;
            return Ok("Web seed added".to_owned());
        }
        if let Some(edit) = request.get("edit") {
            let from = edit["from"].as_str().unwrap_or("");
            let to = edit["to"].as_str().unwrap_or("").trim();
            if !web(&to) {
                return Err((
                    "The web seed did not change".to_owned(),
                    "Give an http:// or https:// address".to_owned(),
                ));
            }
            self.post("torrents/editWebSeed", &[
                ("hash", hash),
                ("origUrl", from),
                ("newUrl", to),
            ])
            .map_err(failed)?;
            return Ok("Web seed changed".to_owned());
        }
        let url = request["remove"].as_str().unwrap_or("");
        self.post("torrents/removeWebSeeds", &[("hash", hash), ("urls", url)])
            .map_err(failed)?;
        Ok("Web seed removed".to_owned())
    }
}

/// A notice's title, or an error's title and body.
type Outcome = Result<String, (String, String)>;

fn no_torrent() -> Outcome {
    Err((
        "No torrent".to_owned(),
        "Select the torrent again and retry".to_owned(),
    ))
}
