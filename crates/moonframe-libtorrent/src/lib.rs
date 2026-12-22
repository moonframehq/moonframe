//! Riptide's native BitTorrent engine: libtorrent-rasterbar 2.x, the
//! library qBittorrent and Deluge run on, through a small cxx bridge
//! (`include/shim.h`, `src/shim.cpp`). It announces with Riptide's own
//! client ID, honours private torrents, announces to every tracker and tier,
//! and keeps fast-resume data in a folder of its own.
//!
//! Built only where libtorrent is installed (see build.rs); elsewhere
//! [`Engine::new`] says so, and [`available`] is false.

// keep-sorted start
#[cfg(libtorrent)]
#[allow(unsafe_code, unused_qualifications)] // the FFI boundary, generated and checked by cxx
mod bridge;
mod details;
#[cfg(libtorrent)]
#[allow(unsafe_code, unused_qualifications)] // the FFI boundary, generated and checked by cxx
mod details_bridge;
// keep-sorted end

pub use details::{PeerDetail, TorrentDetail, piece};

/// How the session runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// libtorrent's `listen_interfaces`: `0.0.0.0:6881,[::]:6881`, or an
    /// interface name and port (`utun4:41722`) to listen on that alone.
    pub listen_interfaces: String,
    /// libtorrent's `outgoing_interfaces`: empty, or the interface every
    /// outgoing connection must leave by (the VPN's).
    pub outgoing_interfaces: String,
    /// The peer ID prefix, `-RT0100-`.
    pub fingerprint: String,
    pub user_agent: String,
    pub dht: bool,
    pub lsd: bool,
    pub upnp: bool,
    pub natpmp: bool,
    /// Bytes a second; 0 is unlimited.
    pub download_limit: i32,
    pub upload_limit: i32,
    /// Where fast-resume data is kept; empty keeps none.
    pub state_dir: String,
    /// A SOCKS5 proxy every connection goes through; empty: none.
    pub proxy_host: String,
    pub proxy_port: u16,
    /// More of libtorrent's session settings, by their `settings_pack`
    /// name (`connections_limit`, `enable_outgoing_utp`): a number, or 0 and
    /// 1 for a flag. A name libtorrent does not know is left out.
    pub tuning: Vec<Tune>,
    /// How many torrents run at once.
    pub queue: Queue,
}

/// libtorrent's queue: with `enabled` off, every torrent started runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Queue {
    pub enabled: bool,
    /// The most downloading, seeding and running at once; -1 no limit.
    pub downloads: i32,
    pub seeds: i32,
    pub total: i32,
    /// Torrents slower than these (bytes a second) for `slow_seconds` are
    /// not counted against the limits.
    pub ignore_slow: bool,
    pub slow_down: i32,
    pub slow_up: i32,
    pub slow_seconds: i32,
}

/// A torrent's queue place and the options libtorrent keeps for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Its place in the download queue from 0; -1 when not queued (a seed).
    pub queue_position: i32,
    /// Started under the queue's limits; off: forced, or stopped.
    pub auto_managed: bool,
    pub sequential: bool,
    pub super_seeding: bool,
}

/// One of libtorrent's settings by name, and its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tune {
    pub name: String,
    pub value: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub hash: String,
    pub name: String,
    pub save_path: String,
    pub total_size: i64,
    pub total_wanted: i64,
    pub total_done: i64,
    pub progress: f32,
    /// libtorrent's `torrent_status::state_t`: 1 checking files, 2 fetching
    /// metadata, 3 downloading, 4 finished, 5 seeding, 7 checking resume data.
    pub state: i32,
    pub paused: bool,
    pub download_rate: i32,
    pub upload_rate: i32,
    pub all_time_upload: i64,
    pub all_time_download: i64,
    pub num_seeds: i32,
    pub num_peers: i32,
    pub num_complete: i32,
    pub num_incomplete: i32,
    pub current_tracker: String,
    pub is_private: bool,
    pub has_metadata: bool,
    pub added_time: i64,
    pub completed_time: i64,
    pub seeding_seconds: i64,
    pub error: String,
    pub options: Options,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackerInfo {
    pub url: String,
    pub tier: i32,
    pub working: bool,
    pub updating: bool,
    pub contacted: bool,
    pub message: String,
    /// -1 when the tracker has not said.
    pub seeds: i32,
    pub leeches: i32,
    pub downloaded: i32,
    /// Seconds until the next announce.
    pub next_announce: i64,
    pub fails: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileInfo {
    pub index: i32,
    pub path: String,
    pub size: i64,
    pub done: i64,
    /// 0 skip, 1 to 7 low to top (4 the default).
    pub priority: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PeerInfo {
    pub ip: String,
    pub port: u16,
    pub client: String,
    pub progress: f32,
    pub down: i32,
    pub up: i32,
    pub flags: String,
}

/// A torrent option switched on or off with [`Engine::set_option`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    /// Pieces in order, for watching while it downloads.
    Sequential = 0,
    /// BEP 16: each peer is offered pieces no other has.
    SuperSeeding = 1,
    /// Run past the queue's limits (off: back under them).
    ForceStart = 2,
}

/// Where [`Engine::queue_move`] moves a torrent in the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Up = 0,
    Down = 1,
    Top = 2,
    Bottom = 3,
}

/// Whether this build carries the engine.
/// A line for the engine log: an alert, or a peer libtorrent blocked
/// (`peer`, with its `ip`). `level` is qBittorrent's: 2 info, 4 warning.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogLine {
    pub peer: bool,
    pub level: i32,
    pub message: String,
    pub ip: String,
}

pub fn available() -> bool {
    cfg!(libtorrent)
}

#[cfg(libtorrent)]
mod engine;
#[cfg(libtorrent)]
pub use engine::Engine;

#[cfg(not(libtorrent))]
mod stub;
#[cfg(not(libtorrent))]
pub use stub::Engine;
