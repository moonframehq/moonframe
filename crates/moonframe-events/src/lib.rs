//! What the user's services say, in one log: CI runs, alerts and whatever
//! else can send a webhook, with what is wrong now.
//!
//! - [`native`]: the `events` provider. The user connects a service in
//!   Settings, Connections; until then it does nothing.
//! - [`mcp`]: `moonframe mcp events`, an MCP server over stdio with the tool
//!   `events_recent`, answered by the app.
//!
//! **How it hears.** A push is a hint and what a service keeps is the truth:
//! `push` listens over ntfy and a Sheprd relay, `pull` reads the services
//! back on a start, after a sleep or a lost connection, and every few
//! minutes. `docs/events.md` says how nothing is lost. GitHub is read with the
//! account the user signed in to, which the `accounts` provider asks: its
//! token never comes here.
//!
//! **Who may read.** Nothing of the log is in `app`, which every mod reads. A
//! window asks, `{ show = { words? } }`, and hears `{ events = { state, now,
//! problems, lines, sources } }` then and as it changes; `state` is "ready",
//! "asking", "refused", "off", "empty" or "unavailable". The user is asked
//! once for each window, and once for the app's agents, and Settings turns
//! any source off for any of them. `{ leave = true }` ends it, `{ stop = true
//! }` gives the yes back. One that may read also sends `{ snooze = { id,
//! hours } }`, `{ seen = <source> }` and `{ refresh = true }`.
//!
//! Any mod may add to the log: `{ say = { title, text?, state?, key? } }`. Its
//! events are kept apart by its name, so none passes for a service's.
//!
//! The mods in provider.toml's `[settings] accounts` connect services: they
//! send `{ watch }`, `{ add }`, `{ token }`, `{ remove }` and `{ setup }`, and
//! alone hear the addresses and secrets to give each service, as `{ connect =
//! { sources, github, setup?, error? } }`.

// keep-sorted start
mod consent;
mod desk;
mod engine;
mod event;
mod keys;
mod kinds;
mod log;
pub mod mcp;
mod provider;
mod pull;
mod push;
mod relay;
mod signed;
mod source;
mod store;
mod time;
mod told;
// keep-sorted end

pub use provider::{native, socket};
