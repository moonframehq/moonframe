//! Where the computer is, for an agent that needs it to help.
//!
//! - [`native`]: the `location` provider. An app that has it answers
//!   [`mcp`]'s questions on a socket only the user can open, asking the
//!   system for one position each time. It shares `app.location = {
//!   available, error? }`, never the position.
//! - [`mcp`]: `moonframe mcp location`, an MCP server over stdio with the
//!   tool `user_location`. The system gives a position to the app the user
//!   allowed, not to a program an agent runs, so the tool asks the app.
//!
//! macOS only, and only from an app bundle: CoreLocation serves no other.

// keep-sorted start
#[cfg(target_os = "macos")]
mod mac;
pub mod mcp;
mod provider;
// keep-sorted end

pub use provider::{native, socket};

/// One position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fix {
    pub lat: f64,
    pub lon: f64,
    /// How far off it may be.
    pub meters: f64,
}
