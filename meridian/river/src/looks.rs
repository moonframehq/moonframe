//! `--looks DESKTOP.json LOOKS_FOLDER`: a desktop drawn by a look.
//!
//! Screens slide over each other, windows overlap and share frames as tabs.
//! A look only draws. What a click or a key does is decided here, so every
//! look behaves the same and none needs Rust.

// keep-sorted start
#[cfg(target_os = "linux")]
mod canvas;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod config;
#[cfg(target_os = "linux")]
mod desk;
#[cfg(target_os = "linux")]
mod events;
#[cfg(target_os = "linux")]
mod images;
#[cfg(target_os = "linux")]
mod input;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod model;
#[cfg(target_os = "linux")]
mod protocol;
#[cfg(target_os = "linux")]
mod render;
// keep-sorted end

#[cfg(target_os = "linux")]
use desk::Desk;
#[cfg(target_os = "linux")]
pub use events::run;
