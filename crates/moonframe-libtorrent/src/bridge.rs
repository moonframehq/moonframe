//! The cxx bridge to include/shim.h.

#[cxx::bridge(namespace = "riptide")]
pub(crate) mod ffi {
    struct Settings {
        listen_interfaces: String,
        outgoing_interfaces: String,
        fingerprint: String,
        user_agent: String,
        dht: bool,
        lsd: bool,
        upnp: bool,
        natpmp: bool,
        download_limit: i32,
        upload_limit: i32,
        state_dir: String,
        proxy_host: String,
        proxy_port: u16,
        tuning: Vec<Tune>,
        queue: Queue,
    }

    struct Queue {
        enabled: bool,
        downloads: i32,
        seeds: i32,
        total: i32,
        ignore_slow: bool,
        slow_down: i32,
        slow_up: i32,
        slow_seconds: i32,
    }

    struct Options {
        queue_position: i32,
        auto_managed: bool,
        sequential: bool,
        super_seeding: bool,
    }

    struct Tune {
        name: String,
        value: i32,
    }

    struct Status {
        hash: String,
        name: String,
        save_path: String,
        total_size: i64,
        total_wanted: i64,
        total_done: i64,
        progress: f32,
        state: i32,
        paused: bool,
        download_rate: i32,
        upload_rate: i32,
        all_time_upload: i64,
        all_time_download: i64,
        num_seeds: i32,
        num_peers: i32,
        num_complete: i32,
        num_incomplete: i32,
        current_tracker: String,
        is_private: bool,
        has_metadata: bool,
        added_time: i64,
        completed_time: i64,
        seeding_seconds: i64,
        error: String,
        options: Options,
    }

    struct TrackerInfo {
        url: String,
        tier: i32,
        working: bool,
        updating: bool,
        contacted: bool,
        message: String,
        seeds: i32,
        leeches: i32,
        downloaded: i32,
        next_announce: i64,
        fails: i32,
    }

    struct FileInfo {
        index: i32,
        path: String,
        size: i64,
        done: i64,
        priority: i32,
    }

    struct PeerInfo {
        ip: String,
        port: u16,
        client: String,
        progress: f32,
        down: i32,
        up: i32,
        flags: String,
    }

    struct LogLine {
        peer: bool,
        level: i32,
        message: String,
        ip: String,
    }

    unsafe extern "C++" {
        include!("moonframe-libtorrent/include/shim.h");

        type Session;

        fn hold(self: Pin<&mut Session>, paused: bool);
        fn bound(self: &Session, settings: &Settings) -> bool;
        fn export_torrent(self: &Session, hash: &str) -> Result<Vec<u8>>;
        fn dht_nodes(self: &Session) -> i64;
        fn move_storage(self: Pin<&mut Session>, hash: &str, path: &str) -> Result<()>;
        fn rename_file(self: Pin<&mut Session>, hash: &str, index: i32, path: &str) -> Result<()>;
        fn new_session(settings: &Settings, paused: bool) -> Result<UniquePtr<Session>>;
        fn libtorrent_version() -> String;
        fn apply(self: Pin<&mut Session>, settings: &Settings);
        fn add_magnet(
            self: Pin<&mut Session>,
            uri: &str,
            save_path: &str,
            paused: bool,
        ) -> Result<String>;
        fn add_torrent(
            self: Pin<&mut Session>,
            bytes: &[u8],
            save_path: &str,
            paused: bool,
            skip_check: bool,
            sequential: bool,
        ) -> Result<String>;
        fn remove(self: Pin<&mut Session>, hash: &str, delete_files: bool) -> bool;
        fn pause(self: Pin<&mut Session>, hash: &str) -> bool;
        fn resume(self: Pin<&mut Session>, hash: &str) -> bool;
        fn reannounce(self: Pin<&mut Session>, hash: &str) -> bool;
        fn recheck(self: Pin<&mut Session>, hash: &str) -> bool;
        fn check_then_stop(self: Pin<&mut Session>, hash: &str) -> bool;
        fn set_file_priority(
            self: Pin<&mut Session>,
            hash: &str,
            index: i32,
            priority: i32,
        ) -> bool;
        fn statuses(self: &Session) -> Vec<Status>;
        // Per-torrent options and the queue (src/options.cpp).
        fn set_limits(self: Pin<&mut Session>, hash: &str, up: i32, down: i32) -> bool;
        fn set_option(self: Pin<&mut Session>, hash: &str, option: i32, on: bool) -> bool;
        fn set_first_last(self: Pin<&mut Session>, hash: &str, on: bool) -> bool;
        fn queue_move(self: Pin<&mut Session>, hash: &str, to: i32) -> bool;
        fn trackers(self: &Session, hash: &str) -> Vec<TrackerInfo>;
        fn files(self: &Session, hash: &str) -> Vec<FileInfo>;
        fn peers(self: &Session, hash: &str) -> Vec<PeerInfo>;
        fn poll(self: Pin<&mut Session>) -> Vec<String>;
        fn save_changed(self: Pin<&mut Session>);
        fn listen_error(self: &Session) -> String;
        fn external_address(self: &Session) -> String;
        fn take_log(self: Pin<&mut Session>) -> Vec<LogLine>;
        /// Blocks every address from each pair's first to its second.
        fn set_ip_filter(self: Pin<&mut Session>, ranges: &Vec<String>);
    }
}

// Session is driven from one thread at a time; libtorrent's session is
// safe to call from any thread.
unsafe impl Send for ffi::Session {}
