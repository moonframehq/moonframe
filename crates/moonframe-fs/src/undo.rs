//! A desktop host's undo of moves and renames, for this session only.
//! Deleted or overwritten files have no inverse here.

pub use crate::ops::history::{
    Blocked,
    receipt::{Relocation, Returned, Unmoved},
};
