//! Shared documents that merge.
//!
//! A [`Document`] is a CRDT (Loro): each participant keeps a copy, edits it
//! at once, and copies that have seen the same changes hold the same value,
//! whatever order the changes arrived in. [`Syncer`] keeps documents on a
//! thread of its own, saves them, and hands out the updates to send; it knows
//! nothing of how they travel, so Moonframe's share and Sheprd can both carry
//! them.
//!
//! See `plans/simple-sharing.md`, section 3.

// keep-sorted start
mod document;
mod error;
mod id;
#[cfg(feature = "provider")]
pub mod provider;
mod syncer;
// keep-sorted end

pub use {
    document::{Document, Limits},
    error::Error,
    id::DocId,
    loro,
    syncer::{Events, Syncer},
};
