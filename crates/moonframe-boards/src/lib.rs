//! Boards: data with a name of its own that several windows show, and the
//! user and several agents change at once. Diagrams and private chat progress.
//!
//! - [`board`]: what a board is and the rules of changing it, which know no
//!   file, window or socket. A read never waits; a change is small, whole or
//!   not at all, and refused where it would write over what its writer has
//!   not seen.
//! - [`desk`]: where boards are asked for. One app keeps them, in a file of
//!   its own, and the user's other apps ask it.
//! - [`native`]: the `boards` provider, which sends a window the board it
//!   shows and each change to it.
//! - [`fill`]: the boards a chat shows, for a copy of it to send.
//! - [`mcp`]: `moonframe mcp boards`, the tools agents use.
//!
//! Nothing of a board is in `app`, which every mod reads.

// keep-sorted start
mod access;
mod agents;
mod answers;
mod author;
pub mod board;
mod copied;
pub mod desk;
mod diagram;
mod host;
pub mod mcp;
mod progress;
mod provider;
mod store;
mod threads;
mod window;
// keep-sorted end

pub use {agents::servers, copied::fill, provider::native};
