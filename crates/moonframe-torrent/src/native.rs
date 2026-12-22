//! Riptide's own engine (libtorrent, through moonframe-libtorrent), behind
//! the same Web API qBittorrent answers: `sync/maindata`, `torrents/*`,
//! `app/preferences` and the rest are answered here, in process, so the
//! views, the actions and the VPN guard work on either engine unchanged.
//! The loopback API serves a subset to Sonarr and Radarr.
//!
//! It announces as `-RT0100-` (Riptide 0.1.0.0), never as another client.

// keep-sorted start
mod automation;
mod delta;
mod details;
mod feeds;
mod files;
mod log;
mod option_routes;
mod options;
mod preferences;
mod routes;
mod share;
mod store;
mod tuning;
// keep-sorted end

use {
    crate::qbit::Failure,
    moonframe_libtorrent::{Engine, Settings, Status},
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        env,
        net::IpAddr,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
    store::Store,
};

#[cfg(test)]
mod bench;

/// Riptide's version, as trackers see it in the peer ID and User-Agent.
const VERSION: &str = "0.1.0";
/// The peer ID prefix: Riptide 0.1.0.0, Azureus style.
const FINGERPRINT: &str = "-RT0100-";
/// How often trackers are read for the error flags (each torrent's list).
const TRACKERS: Duration = Duration::from_secs(10);
/// How often a blocklist that could not be read is tried again.
const FILTER_RETRY: Duration = Duration::from_secs(30);
/// How often changed torrents save their fast-resume data.
const RESUME: Duration = Duration::from_secs(60);

pub(crate) struct Native {
    automation: automation::Automation,
    feeds: feeds::Feeds,
    options: options::Options,
    engine: Engine,
    store: Store,
    file: PathBuf,
    cursor: delta::Cursor,
    /// Per torrent: its tracker URLs, an error, an unreachable one.
    trackers: BTreeMap<String, (Vec<String>, bool, bool)>,
    trackers_at: Option<Instant>,
    saved_at: Instant,
    problems: Vec<String>,
    log: log::Ring,
    /// Share limits the last sync found reached (`share.rs`).
    share_due: Vec<(String, &'static str)>,
    /// Torrents to give first and last pieces priority once their metadata
    /// comes (a magnet's, or any after a restart).
    first_last_due: Vec<String>,
    dormant: bool,
    /// When the blocklist last could not be read: tried again until it can.
    filter_failed: Option<Instant>,
}

impl Native {
    /// Start the engine, its state under `folder` (fast-resume data and the
    /// store), downloading to `~/Downloads/Riptide` unless the store says
    /// otherwise.
    pub(crate) fn start(folder: &Path, dormant: bool) -> Result<Self, String> {
        let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let file = folder.join("native.json");
        let store = Store::load(&file, &home.join("Downloads").join("Riptide"));
        let options = options::Options::load(folder);
        let engine = Engine::start(&settings(&store, &options, &folder.join("resume")), dormant)?;
        let mut native = Self {
            automation: automation::Automation::open(folder.join("automation.json")),
            feeds: feeds::Feeds::open(folder.join("rss.json"))?,
            first_last_due: options.first_last(),
            options,
            engine,
            store,
            file,
            cursor: delta::Cursor::default(),
            trackers: BTreeMap::new(),
            trackers_at: None,
            saved_at: Instant::now(),
            problems: Vec::new(),
            log: log::Ring::started(&Self::version()),
            share_due: Vec::new(),
            dormant,
            filter_failed: None,
        };
        native.filter();
        Ok(native)
    }

    /// Give libtorrent its one IP filter: the peers banned from the details
    /// pane (`banned.json`), the settings' banned addresses and blocklist.
    fn filter(&mut self) {
        let (mut ranges, problem) = self.store.tuning.blocked();
        ranges.extend(self.banned().into_iter().map(|ip| (ip.clone(), ip)));
        self.engine.set_ip_filter(&ranges);
        // Said once, not at every retry.
        if self.filter_failed.is_none() {
            self.problems.extend(problem.clone());
        }
        self.filter_failed = problem.is_some().then(Instant::now);
    }

    pub(crate) fn version() -> String {
        format!("v{VERSION} (libtorrent {})", Engine::version())
    }

    pub(crate) fn hold(&mut self, held: bool) {
        if !held && self.dormant {
            self.activate();
        }
        self.engine.hold(held);
    }

    pub(crate) fn verify(&mut self) -> bool {
        if self.dormant {
            self.activate();
        }
        self.engine.bound(&settings(
            &self.store,
            &self.options,
            &self.file.with_file_name("resume"),
        ))
    }

    fn activate(&mut self) {
        self.dormant = false;
        self.engine.apply(&settings(
            &self.store,
            &self.options,
            &self.file.with_file_name("resume"),
        ));
    }

    fn apply(&mut self) {
        if !self.dormant {
            self.activate();
        }
        self.store.save(&self.file);
    }

    /// Keep libtorrent's alerts flowing and its resume data saved.
    fn housekeeping(&mut self) {
        // Everyone stays blocked until the blocklist can be read again.
        if self
            .filter_failed
            .is_some_and(|at| at.elapsed() >= FILTER_RETRY)
        {
            self.filter();
        }
        self.problems.extend(self.engine.poll());
        self.log.take(self.engine.take_log());
        self.run_schedule();
        let excess = self.problems.len().saturating_sub(20);
        self.problems.drain(..excess);
        if self.saved_at.elapsed() >= RESUME {
            self.engine.save_changed();
            self.saved_at = Instant::now();
        }
        self.apply_first_last();
    }

    fn read_trackers(&mut self, statuses: &[Status]) {
        if self.trackers_at.is_some_and(|at| at.elapsed() < TRACKERS) {
            return;
        }
        self.trackers_at = Some(Instant::now());
        self.trackers = statuses
            .iter()
            .map(|status| {
                let list = self.engine.trackers(&status.hash);
                let urls = list.iter().map(|t| t.url.clone()).collect();
                let error = list
                    .iter()
                    .any(|t| t.contacted && !t.working && !t.message.is_empty() && t.fails == 0);
                let unreachable =
                    !list.is_empty() && list.iter().all(|t| t.fails > 0 && !t.working);
                (status.hash.clone(), (urls, error, unreachable))
            })
            .collect();
    }

    /// `torrents/add`: magnet links and .torrent URLs (`urls`, one a line)
    /// and .torrent files, with qBittorrent's fields.
    pub(crate) fn post_multipart(
        &mut self,
        path: &str,
        fields: &[(&str, &str)],
        files: &[(&str, &str, &[u8])],
    ) -> Result<String, Failure> {
        if path != "torrents/add" {
            return Err(Failure::Status(404));
        }
        let field = |key: &str| {
            fields
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| (*v).to_owned())
                .unwrap_or_default()
        };
        let category = field("category");
        let tags: Vec<String> = field("tags")
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect();
        if !category.is_empty() && !category_name_ok(&category) {
            return Err(Failure::Refused(400, "not a category name".to_owned()));
        }
        // A new category gets a folder of its own under the default one.
        if !category.is_empty() && !self.store.categories.contains_key(&category) {
            self.store
                .categories
                .insert(category.clone(), String::new());
        }
        let save_path = match field("savepath") {
            path if !path.is_empty() => path,
            _ => self.store.folder(&category),
        };
        // qBittorrent's `stopCondition=FilesChecked`: check, then stop.
        let check_only = field("stopCondition") == "FilesChecked";
        // Neither said: the settings window's "Add stopped".
        let stopped = match (field("stopped").as_str(), field("paused").as_str()) {
            ("true", _) | (_, "true") => true,
            ("false", _) | (_, "false") => false,
            _ => self.store.tuning.add_stopped,
        };
        let paused = check_only || stopped;
        let skip = !check_only && field("skip_checking") == "true";
        let sequential = field("sequentialDownload") == "true";
        let mut added = Vec::new();
        for link in field("urls")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            let hash = if link.to_ascii_lowercase().starts_with("magnet:") {
                self.engine.add_magnet(link, &save_path, paused)
            } else {
                self.download(link).and_then(|bytes| {
                    self.engine
                        .add_torrent(&bytes, &save_path, paused, skip, sequential)
                })
            };
            added.push(hash.map_err(|problem| Failure::Refused(415, problem))?);
        }
        for (_, _, bytes) in files {
            let hash = self
                .engine
                .add_torrent(bytes, &save_path, paused, skip, sequential)
                .map_err(|problem| Failure::Refused(415, problem))?;
            added.push(hash);
        }
        if field("firstLastPiecePrio") == "true" {
            for hash in &added {
                self.first_last(hash, true);
            }
        }
        if check_only {
            for hash in &added {
                self.engine.check_then_stop(hash);
            }
        }
        self.store.tags.extend(tags.iter().cloned());
        for hash in &added {
            self.store
                .torrents
                .insert(hash.clone(), (category.clone(), tags.clone()));
        }
        self.store.save(&self.file);
        self.trackers_at = None;
        Ok(json!({ "added_torrent_ids": added, "success_count": added.len(), "failure_count": 0, "pending_count": 0 }).to_string())
    }

    /// `all`, or hashes joined by `|`.
    fn hashes(&self, text: &str) -> Vec<String> {
        if text == "all" {
            return self.engine.statuses().into_iter().map(|s| s.hash).collect();
        }
        text.split('|')
            .filter(|h| !h.is_empty())
            .map(str::to_owned)
            .collect()
    }

    fn trackers_of(&self, hash: &str) -> Value {
        let private = self
            .engine
            .statuses()
            .iter()
            .any(|s| s.hash == hash && s.is_private);
        let mut rows: Vec<Value> = ["** [DHT] **", "** [PeX] **", "** [LSD] **"]
            .iter()
            .map(|name| {
                json!({
                    "url": name, "tier": -1, "num_seeds": 0, "num_leeches": 0, "num_downloaded": 0,
                    "status": if private { 0 } else { 2 },
                    "msg": if private { "This torrent is private" } else { "" },
                })
            })
            .collect();
        for t in self.engine.trackers(hash) {
            let status = if t.updating {
                3
            } else if t.working {
                2
            } else if t.fails > 0 {
                4
            } else if t.contacted && !t.message.is_empty() {
                5
            } else {
                1
            };
            rows.push(json!({
                "url": t.url, "tier": t.tier, "status": status, "msg": t.message,
                "num_seeds": t.seeds, "num_leeches": t.leeches, "num_downloaded": t.downloaded,
                "endpoints": [{ "next_announce": crate::now() + t.next_announce }],
            }));
        }
        Value::Array(rows)
    }

    fn files_of(&self, hash: &str) -> Value {
        self.engine
            .files(hash)
            .into_iter()
            .map(|f| {
                #[allow(clippy::cast_precision_loss)]
                let progress = if f.size > 0 { f.done as f64 / f.size as f64 } else { 1.0 };
                // libtorrent's 4 is qBittorrent's 1 (normal).
                let priority = match f.priority {
                    0 => 0,
                    6 => 6,
                    7 => 7,
                    _ => 1,
                };
                json!({ "index": f.index, "name": f.path, "size": f.size, "progress": progress, "priority": priority })
            })
            .collect()
    }
}

/// libtorrent's settings from the store: bound to the interface when one
/// is set, for listening and for every outgoing connection.
fn settings(store: &Store, options: &options::Options, resume: &Path) -> Settings {
    let port = store.listen_port;
    let (listen, outgoing) = if store.interface.is_empty() {
        (format!("0.0.0.0:{port},[::]:{port}"), String::new())
    } else {
        (
            format!("{}:{port}", store.interface),
            store.interface.clone(),
        )
    };
    let (proxy_host, proxy_port) = match store.proxy.rsplit_once(':') {
        Some((host, port)) => (host.to_owned(), port.parse().unwrap_or(1080)),
        None => (String::new(), 0),
    };
    let (down, up) = if store.alt_speeds {
        (store.alt_down, store.alt_up)
    } else {
        (store.down, store.up)
    };
    Settings {
        listen_interfaces: listen,
        outgoing_interfaces: outgoing,
        fingerprint: FINGERPRINT.to_owned(),
        user_agent: format!("Riptide/{VERSION} libtorrent/{}", Engine::version()),
        dht: store.dht,
        lsd: store.lsd && store.interface.is_empty(),
        upnp: store.upnp && store.interface.is_empty(),
        natpmp: store.upnp && store.interface.is_empty(),
        download_limit: down,
        upload_limit: up,
        state_dir: resume.display().to_string(),
        proxy_host,
        proxy_port,
        tuning: store.tuning.libtorrent(),
        queue: options.queue(),
    }
}

/// qBittorrent's word for what a torrent is doing.
fn state(s: &Status) -> &'static str {
    let done = s.progress >= 1.0;
    // Started past the queue: libtorrent does not manage it.
    let forced = !s.options.auto_managed;
    if !s.error.is_empty() {
        return "error";
    }
    // Stopped by the queue's limits, not by the user.
    if s.paused && s.options.auto_managed {
        return if done {
            "queuedUP"
        } else {
            "queuedDL"
        };
    }
    if s.paused {
        return if done {
            "stoppedUP"
        } else {
            "stoppedDL"
        };
    }
    match s.state {
        1 | 7 => {
            if done {
                "checkingUP"
            } else {
                "checkingDL"
            }
        },
        2 if forced => "forcedMetaDL",
        2 => "metaDL",
        4 | 5 if forced => "forcedUP",
        3 if forced => "forcedDL",
        4 | 5 => {
            if s.upload_rate > 0 {
                "uploading"
            } else {
                "stalledUP"
            }
        },
        _ => {
            if s.download_rate > 0 {
                "downloading"
            } else {
                "stalledDL"
            }
        },
    }
}

fn global_ratio(statuses: &[Status]) -> String {
    let up: i64 = statuses.iter().map(|s| s.all_time_upload).sum();
    let down: i64 = statuses.iter().map(|s| s.all_time_download).sum();
    if down == 0 {
        return "0.00".to_owned();
    }
    #[allow(clippy::cast_precision_loss)]
    let ratio = up as f64 / down as f64;
    format!("{ratio:.2}")
}

/// The network interfaces and their addresses, as qBittorrent lists them.
fn interfaces() -> Vec<(String, Vec<String>)> {
    let Ok(networks) = sysinfo::Networks::new_with_refreshed_list() else {
        return Vec::new();
    };
    let mut list: Vec<(String, Vec<String>)> = (&networks)
        .into_iter()
        .map(|(name, data)| {
            let addresses = data
                .ip_networks()
                .iter()
                .map(|network| match network.addr {
                    IpAddr::V4(v4) => v4.to_string(),
                    IpAddr::V6(v6) => v6.to_string(),
                })
                .collect();
            (name.to_string_lossy().into_owned(), addresses)
        })
        .collect();
    list.sort();
    list
}

/// Free space on the disk holding `path` (or the nearest folder above it
/// that exists).
fn free_space(path: &Path) -> i64 {
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else {
        return 0;
    };
    let mut target = path.to_path_buf();
    while !target.exists() {
        if !target.pop() {
            break;
        }
    }
    (&disks)
        .into_iter()
        .filter(|disk| target.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len())
        .map_or(0, |disk| {
            i64::try_from(disk.available_space()).unwrap_or(i64::MAX)
        })
}

/// Whether a category name stays a folder under the default one: not
/// absolute, and no `..` (`tv/hd` is a subcategory, as in qBittorrent).
pub(crate) fn category_name_ok(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['/', '\\'])
        && !name.contains(['\\', '\0', ':'])
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

impl Native {
    /// A .torrent from a URL, only by a route the VPN carries: the request
    /// leaves by the default route, so with the session bound to a VPN
    /// interface that must be the default route too (a full tunnel), and
    /// behind a SOCKS5 proxy it is refused (the tracker's site would see
    /// this computer's own address).
    fn download(&self, url: &str) -> Result<Vec<u8>, String> {
        let refused = "Riptide fetches .torrent links only when the VPN carries all traffic: add the file or a magnet link instead";
        if !self.http_allowed() {
            return Err(refused.to_owned());
        }
        download(url)
    }

    fn http_allowed(&self) -> bool {
        self.store.proxy.is_empty()
            && (self.store.interface.is_empty()
                || crate::vpn::default_route().as_deref() == Some(self.store.interface.as_str()))
    }
}

/// A .torrent from a URL, by the default route.
fn download(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .new_agent();
    // The address carries a passkey: say only its masked form.
    let shown = crate::format::mask_tracker(url);
    let quiet =
        |e: ureq::Error| format!("{shown}: {}", crate::format::mask_addresses(&e.to_string()));
    let mut response = agent.get(url).call().map_err(quiet)?;
    response
        .body_mut()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_vec()
        .map_err(quiet)
}
