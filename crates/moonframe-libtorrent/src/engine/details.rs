//! The details pane's calls over the bridge (`details_bridge.rs`).

use {
    super::Engine,
    crate::{PeerDetail, TorrentDetail, details_bridge::ffi},
};

impl Engine {
    pub fn peer_details(&self, hash: &str) -> Vec<PeerDetail> {
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        ffi::peer_details(session, hash)
            .into_iter()
            .map(|p| PeerDetail {
                ip: p.ip,
                port: p.port,
                client: p.client,
                flags: p.flags,
                connection: p.connection,
                encryption: p.encryption,
                progress: p.progress,
                relevance: p.relevance,
                down: p.down,
                up: p.up,
                downloaded: p.downloaded,
                uploaded: p.uploaded,
            })
            .collect()
    }

    pub fn torrent_details(&self, hash: &str) -> TorrentDetail {
        let Some(session) = self.session.as_ref() else {
            return TorrentDetail::default();
        };
        let d = ffi::torrent_details(session, hash);
        TorrentDetail {
            found: d.found,
            pieces: d.pieces,
            piece_size: d.piece_size,
            pieces_have: d.pieces_have,
            created_by: d.created_by,
            comment: d.comment,
            created: d.created,
            wasted: d.wasted,
            connections: d.connections,
            connections_limit: d.connections_limit,
            active_seconds: d.active_seconds,
            availability: d.availability,
            last_complete: d.last_complete,
            info_hash_v1: d.info_hash_v1,
            info_hash_v2: d.info_hash_v2,
        }
    }

    /// One byte a piece: see [`crate::piece`].
    pub fn piece_states(&self, hash: &str) -> Vec<u8> {
        self.session
            .as_ref()
            .map(|s| ffi::piece_states(s, hash))
            .unwrap_or_default()
    }

    /// How many connected peers have each piece.
    pub fn piece_availability(&self, hash: &str) -> Vec<i32> {
        self.session
            .as_ref()
            .map(|s| ffi::piece_availability(s, hash))
            .unwrap_or_default()
    }

    pub fn web_seeds(&self, hash: &str) -> Vec<String> {
        self.session
            .as_ref()
            .map(|s| ffi::web_seeds(s, hash))
            .unwrap_or_default()
    }

    pub fn add_web_seed(&mut self, hash: &str, url: &str) -> bool {
        self.session
            .as_mut()
            .is_some_and(|s| ffi::add_web_seed(s, hash, url))
    }

    pub fn remove_web_seed(&mut self, hash: &str, url: &str) -> bool {
        self.session
            .as_mut()
            .is_some_and(|s| ffi::remove_web_seed(s, hash, url))
    }

    /// Connect to a peer by address; false for a private torrent, whose
    /// peers come from its tracker alone, or an address that is not one.
    pub fn connect_peer(&mut self, hash: &str, ip: &str, port: u16) -> bool {
        self.session
            .as_mut()
            .is_some_and(|s| ffi::connect_peer(s, hash, ip, port))
    }

    /// Block these addresses, and only these: the whole list each time.
    pub fn set_banned(&mut self, addresses: &[String]) {
        if let Some(session) = self.session.as_mut() {
            ffi::set_banned(session, &addresses.to_vec());
        }
    }
}
