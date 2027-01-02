//! A copy of the user's Gmail on this computer, for the chats of an app.
//!
//! The user signs in with an app password. A thread downloads All Mail over
//! IMAP, the newest first, and looks for more every few minutes; what came
//! can be searched at once. The mail itself is Moonmail's work: its IMAP
//! client, its archive (SQLite, each original in a file of its own) and its
//! search index.
//!
//! **Nothing is ever written to Gmail.** The account is a read-only one of
//! Moonmail's, whose writes take a `WriteAccess` this crate never gets, and
//! mailboxes are opened with EXAMINE, so the server refuses them as well.
//!
//! An agent searches with a tool, once the user said yes (through
//! `moonframe-connections`). No mail is in `app`, which every mod reads, and
//! windows are given none.

// keep-sorted start
mod access;
mod gmail;
mod kept;
pub mod mcp;
mod mirror;
mod owner;
mod provider;
mod server;
mod told;
// keep-sorted end

#[cfg(test)]
mod tests;

pub use provider::{native, servers};
