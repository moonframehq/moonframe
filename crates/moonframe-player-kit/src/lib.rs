//! What an exported Mac app holds, for the packager that writes one and the
//! player that opens it. No chat, no window and no ZIP here.

// keep-sorted start
mod identity;
mod info;
pub mod layout;
pub mod luau;
mod package;
mod seed;
mod window;
// keep-sorted end

pub use {
    identity::{Identity, NotAnIdentity},
    info::{FORMAT, Info},
    package::{ContentError, Package, validate},
    seed::{MAX_SEED, Seed, SeedError},
    window::{Finding, layout_problems},
};
