//! Structured workspace records (`collections`): SQLite-backed Projects,
//! Artifacts, Cuts, Beats, Comments, and custom kinds shared across a
//! plugin's mods (`navigation`, `topbar`, `activity`, `right`) and its
//! permitted agents, without writing a custom Rust or Wasm provider.
//!
//! - [`model`]: bounded, validated records, summaries, and query filters.
//! - [`store`]: SQLite WAL storage with strictly read-only readers
//!   (`SQLITE_OPEN_READ_ONLY`, `PRAGMA query_only = ON`) and a dedicated
//!   writer thread so the main UI thread never blocks on disk I/O.
//! - [`provider`]: the `collections` native provider. `app.collections`
//!   publishes only `{ available }`; private namespace data goes directly
//!   to watching views of the owning mod (`{ watch = ... }`).
//! - [`agents`] and [`mcp`]: `moonframe mcp collections`, the scoped MCP
//!   tools (`collection_list`, `collection_get`, `collection_put`,
//!   `collection_patch`, `collection_delete`).

// keep-sorted start
mod agents;
pub mod mcp;
pub mod model;
mod provider;
pub mod store;
// keep-sorted end

pub use {
    agents::servers,
    provider::{file, native},
};
