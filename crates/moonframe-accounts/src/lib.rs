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
//! - A change (sending mail, merging) takes a yes each time, for exactly the request
//!   shown.
//!
//! A party is told apart by its mod's name. An instance another mod mounts,
//! with props of its choosing, is not that party: it has no accounts, and a
//! chat's window mounted by any mod but the shell counts as the mod that
//! mounts it. Any mod can still send a party a message, and agents can look
//! at a view that shows: so what one party asks for and draws is open to the
//! others, but none can make it ask for something its own code does not.
//!
//! The mods that sign in and answer for the user include the components they
//! draw. A package that would replace one of those is asked about as it is
//! installed (moonframe-packages), as is one with a provider of this name.
//!
//! What is taken back ends at once: answers still on their way are not told.
//!
//! Requests wait while the user signs in or decides, for ten minutes a
//! question. One whose agent stopped waiting is never made.
//!
//! From the mods in provider.toml's `[settings] accounts` (the app's shell):
//! - `{ account, token }`, `{ account, cancel = true }`, `{ account,
//!   sign_out = true }`: the messages of the `sign-in` component, answered
//!   `{ reply, action, ok, login | error }`;
//! - `{ answer = <ask's id>, allow = true | false }`;
//! - `{ allow = <party>, account }`, `{ revoke = <party>, account? }`;
//! - `{ details = true }`: the open asks' text once more;
//! - `{ save = true }`: tries again to save what `unsaved` says was not.
//!
//! From any mod: `{ id?, request = { account, path, method?, body? } }`,
//! answered `{ reply = id, ok, status, body, tag? | error }`. `body` is a table
//! or JSON text.
//!
//! Answers to `GET` are kept on disk (moonframe-http-cache) where the service
//! gives them an `ETag` or a date: it is asked each time, and sends one again
//! only when it changed. Two answers with one `tag` are the same, so a window
//! that has it need not draw again. `stored = true` in the request answers
//! with what is kept, and its `age` in seconds since the service last said it
//! holds, or fails at once when nothing is: ask with it first, to draw while
//! the same request without it runs. Signing out drops what was kept.
//!
//! Requests go through an HTTP client of layers (moonframe-http): what is
//! kept, then a pace that leaves a service alone for as long as it asks
//! (`error` says how many seconds), then the token, which no layer sees.
//!
//! `app.accounts = { services = { { id, name, icon, about, access, methods,
//! auth } },
//! asks = { { id, party, account, kind = "access" | "change" } }, grants,
//! denied = { { party, account } }, unsaved? }`. `unsaved` is why the last
//! change could not be saved: it holds until the app quits. What a change would send goes only to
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
