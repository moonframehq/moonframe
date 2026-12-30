//! The log a window is replayed from. It holds what the window was drawn
//! from (each mod's state, the providers' data, the window's size) as changes
//! with their times, and what the pointer did. It holds no pictures, and of a
//! chat, unless it is a short one to show others ([`Take::Clip`]), only how much
//! of each message showed: the text stays where chats are kept (see [`said`]).

// keep-sorted start
mod event;
mod log;
mod patch;
pub mod said;
// keep-sorted end

pub use {
    event::{Button, Event, Look, Take},
    log::{Reader, Writer, private_file, private_folder},
    patch::{Mismatch, Patch, apply, diff},
};
