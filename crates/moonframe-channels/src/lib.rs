//! Talking with an app's agents from a messaging service.
//!
//! - A *channel* is one service, by name: `telegram`. It knows who writes and
//!   how to answer them, and hands over only what its user wrote.
//! - The app's chats take that from the [`Hub`], and tell the channel the
//!   answer, or what the agent waits for.
//!
//! The two are providers of one process, and what they say passes from one to
//! the other here: never through a mod, which could then speak as the user.
//!
//! With the `telegram` feature it has the first channel: the `telegram` native
//! provider (see [`telegram`]).

mod hub;
#[cfg(feature = "telegram")]
pub mod telegram;

pub use hub::{Ask, Hearing, Hub, Place, Serving, Told, shared};
