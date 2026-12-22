//! Per-torrent options and the queue: nothing to set without libtorrent.

use crate::{Engine, Move, Toggle};

impl Engine {
    pub fn set_limits(&mut self, _hash: &str, _up: i32, _down: i32) -> bool {
        false
    }

    pub fn set_option(&mut self, _hash: &str, _option: Toggle, _on: bool) -> bool {
        false
    }

    pub fn set_first_last(&mut self, _hash: &str, _on: bool) -> bool {
        false
    }

    pub fn queue_move(&mut self, _hash: &str, _to: Move) -> bool {
        false
    }
}
