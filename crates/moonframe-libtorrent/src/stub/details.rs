//! The details pane's calls, with no libtorrent: nothing to read.

use {
    super::Engine,
    crate::{PeerDetail, TorrentDetail},
};

impl Engine {
    pub fn peer_details(&self, _hash: &str) -> Vec<PeerDetail> {
        Vec::new()
    }

    pub fn torrent_details(&self, _hash: &str) -> TorrentDetail {
        TorrentDetail::default()
    }

    pub fn piece_states(&self, _hash: &str) -> Vec<u8> {
        Vec::new()
    }

    pub fn piece_availability(&self, _hash: &str) -> Vec<i32> {
        Vec::new()
    }

    pub fn web_seeds(&self, _hash: &str) -> Vec<String> {
        Vec::new()
    }

    pub fn add_web_seed(&mut self, _hash: &str, _url: &str) -> bool {
        false
    }

    pub fn remove_web_seed(&mut self, _hash: &str, _url: &str) -> bool {
        false
    }

    pub fn connect_peer(&mut self, _hash: &str, _ip: &str, _port: u16) -> bool {
        false
    }

    pub fn set_banned(&mut self, _addresses: &[String]) {}
}
