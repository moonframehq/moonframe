//! Agent sessions as a map: a bubble for each, sized by how long it worked,
//! packed in a circle for each project, agent or computer, joined to the one
//! that started it. A timeline under it goes back through the days.
//!
//! [`Board`] is what is drawn, read once from JSON text. [`time`] says how
//! each session stood at a moment, [`layout`] places them, and [`view`] draws
//! them with GPUI. Everything that moves with the pointer or the playhead
//! happens here, so the Luau that shows a map runs only for what it shows
//! beside it.
//!
//! [`talk`] is the other half: what the agents, their sub-agents and the user
//! said to each other, as [`view::TalkView`] lists and replays it. [`flow`] is
//! what that view plays instead when it is given one: events between mods.

// keep-sorted start
pub mod board;
pub mod find;
pub mod flow;
pub mod layout;
pub mod summary;
pub mod talk;
pub mod time;
#[cfg(feature = "view")]
pub mod view;
// keep-sorted end

pub use {
    board::{Agent, Board, Group},
    flow::Flow,
    talk::Talk,
};
