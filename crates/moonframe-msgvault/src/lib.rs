//! Searches of the user's msgvault archive (mail, chats, meetings), for the
//! chats of an app and the windows beside them.
//!
//! An agent searches with a tool; the chat it belongs to shows where the
//! search is and what it found as that comes. msgvault tells no progress, so
//! a search is one question a year, the newest first ([`query`]), and what
//! shows is what was really read.
//!
//! The user is asked once before the app's agents read any of it (through
//! `moonframe-connections`). A window sees only what its own chat's agent
//! found, never the archive, and nothing found is in `app`, which every mod
//! reads. msgvault itself is asked through its command, so its whole search
//! language works, and an archive on another computer too. Nothing is ever
//! written to it.

// keep-sorted start
mod archive;
mod board;
mod files;
mod kept;
pub mod mcp;
mod provider;
mod query;
mod sample;
mod text;
mod vault;
mod window;
// keep-sorted end

pub use provider::{native, servers};
