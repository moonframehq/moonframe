//! What the user and their agents asked an app to remember.
//!
//! - [`native`]: the `memories` provider. It keeps them in one SQLite file
//!   all of the user's Moonframe apps share, each memory for every app or
//!   for one, shares them as `app.memories`, and takes changes from the mods
//!   its settings name in `managers`.
//! - [`mcp`]: `moonframe mcp memories`, an MCP server over stdio with the
//!   tools `memory_search`, `memory_add`, `memory_update` and
//!   `memory_forget`. They ask the app that runs, so what an agent saves
//!   shows at once.
//!
//! What the user pins goes before the first prompt of each new chat
//! ([`words`], which the `chat` provider asks for). An agent can't pin, nor
//! change what is pinned: a page it read could have told it to.

// keep-sorted start
mod brief;
pub mod mcp;
mod provider;
mod store;
mod words;
// keep-sorted end

pub use provider::{file, native, socket, words};
