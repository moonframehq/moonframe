//! The cxx bridge to include/details.h: the details pane's calls, on the
//! session `bridge.rs` declares.

#[cxx::bridge(namespace = "riptide")]
pub(crate) mod ffi {
    struct PeerDetail {
        ip: String,
        port: u16,
        client: String,
        flags: String,
        connection: String,
        encryption: String,
        progress: f32,
        relevance: f32,
        down: i32,
        up: i32,
        downloaded: i64,
        uploaded: i64,
    }

    struct TorrentDetail {
        found: bool,
        pieces: i32,
        piece_size: i32,
        pieces_have: i32,
        created_by: String,
        comment: String,
        created: i64,
        wasted: i64,
        connections: i32,
        connections_limit: i32,
        active_seconds: i64,
        availability: f32,
        last_complete: i64,
        info_hash_v1: String,
        info_hash_v2: String,
    }

    unsafe extern "C++" {
        include!("moonframe-libtorrent/include/details.h");

        type Session = crate::bridge::ffi::Session;

        fn peer_details(session: &Session, hash: &str) -> Vec<PeerDetail>;
        fn torrent_details(session: &Session, hash: &str) -> TorrentDetail;
        fn piece_states(session: &Session, hash: &str) -> Vec<u8>;
        fn piece_availability(session: &Session, hash: &str) -> Vec<i32>;
        fn web_seeds(session: &Session, hash: &str) -> Vec<String>;
        fn add_web_seed(session: Pin<&mut Session>, hash: &str, url: &str) -> bool;
        fn remove_web_seed(session: Pin<&mut Session>, hash: &str, url: &str) -> bool;
        fn connect_peer(session: Pin<&mut Session>, hash: &str, ip: &str, port: u16) -> bool;
        fn set_banned(session: Pin<&mut Session>, addresses: &Vec<String>);
    }
}
