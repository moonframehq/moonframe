//! The `agent_skill` native provider: the skill an app ships for coding
//! agents, copied to where they look for skills once the user says so.
//!
//! The skill is a folder beside provider.toml, named by `[settings] skill`.
//! `app.agent_skill` is `{ available, offer, places, error? }`:
//! - `places`: `{ id, name, path, state }`, one for each folder agents read.
//!   `state` is `missing`, `installed`, or `yours`: a copy the user edited, or
//!   a folder the app did not put there. The app never writes over that one.
//! - `offer`: the user made a plugin (a folder linked as a package), has the
//!   skill nowhere and was not asked before.
//!
//! Messages, only from the mods in `[settings] writers` and what they draw:
//! - `{ look = true }`: reads the folders and the packages again.
//! - `{ install = { "<id>" } }`, `{ remove = "<id>" }`, `{ decline = true }`.
//!   Each of them answers the offer for good.
//!
//! An installed copy that is as the app left it is replaced at launch by a
//! newer version's. Until the offer is answered the system tells it when the
//! user's packages change; nothing runs between that and messages.

// keep-sorted start
mod copy;
mod provider;
mod watch;
// keep-sorted end

pub use provider::native;
