//! A layer of `moonframe-http` that keeps answers to `GET` requests on disk,
//! so that windows can ask the same thing often: the server is asked every
//! time, but sends an answer again only when it changed.
//!
//! - It sends what it knows of the stored answer (its `ETag`, its
//!   `Last-Modified`) with the request. A `304 Not Modified` has no body: the
//!   stored answer is the answer. No time is guessed at which one goes stale.
//! - [`Cache::stored`] is what is stored, without asking: to draw at once
//!   while the request runs, or offline.
//! - Identical requests at the same time share one.
//!
//! Only a request with a [`Scope`] among its extensions goes through it, which
//! says whose answers those are. One without an `ETag` or a `Last-Modified`
//! cannot be checked, and is not stored; nor is one that says `no-store`.
//!
//! Where answers are kept is a [`Store`]; [`Disk`] is the one apps use. No
//! answer stays in memory once its readers have it.
//!
//! Every call may wait on the disk or the server: never make one on the main
//! thread.

// keep-sorted start
mod cache;
mod call;
mod disk;
mod flight;
mod kept;
// keep-sorted end
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;

pub use {
    cache::{Cache, Scope},
    call::Key,
    disk::{Bounds, Disk},
};

use std::{io, time::SystemTime};

/// Where answers are kept, as bytes the cache alone understands.
///
/// `server` names whose answers they are, and is any text: a store that makes
/// a path of it must not use it as it is.
pub trait Store: Send + Sync {
    /// `None` when nothing is kept there.
    fn load(&self, server: &str, key: &Key) -> io::Result<Option<Found>>;
    /// Replaces what was there, whole: a reader never sees half of it. A
    /// store may decline one too large for it, and drop others for room.
    fn save(&self, server: &str, key: &Key, bytes: &[u8]) -> io::Result<()>;
    /// The server just said that what is kept there still holds.
    fn touch(&self, server: &str, key: &Key) -> io::Result<()>;
    fn remove(&self, server: &str, key: &Key) -> io::Result<()>;
    /// Drops all of one server's.
    fn forget(&self, server: &str) -> io::Result<()>;
    fn clear(&self) -> io::Result<()>;
}

/// What a [`Store`] has.
#[derive(Clone, Debug)]
pub struct Found {
    pub bytes: Vec<u8>,
    /// When it was saved, or last touched.
    pub checked: SystemTime,
}
