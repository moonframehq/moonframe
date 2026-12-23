//! Accounts the app signs in to for its windows and agents: the `accounts`
//! native provider, and `moonframe mcp accounts`, the tools an agent has.
//!
//! The provider keeps each token and makes every request itself, only to
//! the addresses its service lists ([`service`]). A window or an agent says
//! what to ask, never where a token goes, and hears the answer; no token
//! reaches a mod, an agent, the log or published data.
//!
//! **Who may ask** is the user's to say, by *party*: a mod, by name, which
//! in an app whose agents write windows (Simple's `window-7`) is also the
//! agent that writes it, as whatever that mod reads the agent can too.
//! - Reading an account takes one yes per party, kept until taken back.
//! - A change (sending mail) takes a yes each time, for exactly the request
//!   shown.
//!
//! A party is told apart by its mod's name alone. Another mod can mount it or
//! send it a message, and agents can look at a view that shows: so what one
//! party asks for and draws is open to the others, but none can make it ask
//! for something its own code does not.
//!
//! Requests wait while the user signs in or decides, for ten minutes.
//!
//! From the mods in provider.toml's `[settings] accounts` (the app's shell):
//! - `{ account, token }`, `{ account, cancel = true }`, `{ account,
//!   sign_out = true }`: the messages of the `sign-in` component, answered
//!   `{ reply, action, ok, login | error }`;
//! - `{ answer = <ask's id>, allow = true | false }`;
//! - `{ allow = <party>, account }`, `{ revoke = <party>, account? }`;
//! - `{ details = true }`: the open asks' text once more.
//!
//! From any mod: `{ id?, request = { account, path, method?, body? } }`,
//! answered `{ reply = id, ok, status, body | error }`. `body` is a table or
//! JSON text.
//!
//! `app.accounts = { services = { { id, name, icon, about, access, methods,
//! auth } },
//! asks = { { id, party, account, kind = "access" | "change" } }, grants,
//! denied = { { party, account } } }`. What a change would send goes only to
//! the mods in `accounts`, as `{ ask, what, text }`: it is one window's. They
//! hear `{ ask }` of the other questions, to make room for them.

// keep-sorted start
mod fetch;
mod keep;
pub mod mcp;
mod provider;
mod service;
// keep-sorted end

pub use provider::{native, servers};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests;
