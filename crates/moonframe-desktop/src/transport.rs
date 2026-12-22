//! One approved WAV, one trusted Unix child, one private connection.
//!
//! The host supplies the executable and checks the grant before calling
//! [Peer::play]. Launch the same executable with a private helper mode or
//! a configured companion. Its first action must be [serve], before reading
//! stdin or starting a renderer. File names, grants and sockets never appear
//! in arguments. A native child still has its usual ambient OS privileges.
//!
//! All calls (including dropping a Peer) belong on a worker. Never retry an
//! [Outcome::Unknown] automatically. It may have produced sound already.

// keep-sorted start
mod control;
mod frame;
mod peer;
mod stream;
// keep-sorted end

pub use {
    control::{ControlledPlayback, PeerControl, TransportStatus, serve_controlled},
    peer::{Outcome, Peer},
    stream::{Playback, serve},
};

use std::{io, time::Duration};

// Keep in sync with the audio decoder's encoded input limit. This layer
// cannot depend on the decoder or assume that the sender checked anything.
const MAX_BYTES: usize = 256 * 1024 * 1024;
const VERSION: u8 = 1;
const WINDOW: usize = 4;
const TIMEOUT: Duration = Duration::from_secs(15);
const ACTIVE_STEP: Duration = Duration::from_millis(40);

fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.:".contains(&c))
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid playback protocol")
}
