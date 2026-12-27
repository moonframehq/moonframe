//! The `agent_skill` native provider: the skill an app ships for coding
//! agents, copied to where they look for skills once the user says so.
//!
//! The skill is a folder beside provider.toml, named by `[settings] skill`. Only
//! the app's own folder will do: a package's `agent_skill` does not start.
//! `app.agent_skill` is `{ available, offer, update, places, error? }`:
//! - `places`: `{ id, name, path, state, changed, edited? }`, one for each folder agents
//!   read.
//!   `state` is `missing`, `installed`, or `yours`: a copy the user edited, or
//!   a folder the app did not put there. The app never writes over that one.
//!   `changed`: they edited it, and the app's skill is another since.
//!   `edited`: the folder with the copies they edited that were replaced.
//! - `update`: a copy is `changed`, and the user did not say to keep it for
//!   the skill as it is now.
//! - `offer`: the user made a plugin (a folder linked as a package), has the
//!   skill nowhere and was not asked before. It stays while an install went wrong.
//!
//! Messages, only from the mods in `[settings] writers` and what they draw:
//! - `{ look = true }`: reads the folders and the packages again.
//! - `{ install = { "<id>" } }`, `{ remove = "<id>" }`, `{ decline = true }`.
//! - `{ replace = { "<id>" } }`: the app's skill over a copy they edited, which
//!   moves to `edited`. `{ keep = true }`: no more of it until
//!   the skill changes again.
//!   Each of them answers the offer for good.
//!
//! An installed copy that is as the app left it is replaced at launch when the
//! app's skill changed. Until the offer is answered the system tells it when the
//! user's packages change; nothing runs between that and messages.

// keep-sorted start
mod copy;
mod provider;
mod watch;
// keep-sorted end

pub use provider::native;
