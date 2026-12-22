//! Per-torrent options and the queue, over the bridge.

use crate::{Engine, Move, Toggle};

impl Engine {
    /// Per-torrent rates in bytes a second; 0 is unlimited.
    pub fn set_limits(&mut self, hash: &str, up: i32, down: i32) -> bool {
        self.session
            .as_mut()
            .is_some_and(|s| s.set_limits(hash, up.max(0), down.max(0)))
    }

    pub fn set_option(&mut self, hash: &str, option: Toggle, on: bool) -> bool {
        self.session
            .as_mut()
            .is_some_and(|s| s.set_option(hash, option as i32, on))
    }

    /// The first and last pieces of each file first. False until the
    /// metadata has come.
    pub fn set_first_last(&mut self, hash: &str, on: bool) -> bool {
        self.session
            .as_mut()
            .is_some_and(|s| s.set_first_last(hash, on))
    }

    /// Move a torrent in the download queue; false when it is not queued.
    pub fn queue_move(&mut self, hash: &str, to: Move) -> bool {
        self.session
            .as_mut()
            .is_some_and(|s| s.queue_move(hash, to as i32))
    }
}
