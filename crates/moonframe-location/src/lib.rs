//! Where the computer is, for an agent that needs it to help, and for a
//! map's "Go to My Location" button.
//!
//! - [`native`]: the `location` provider. An app that has it answers
//!   [`mcp`]'s questions on a socket only the user can open, asking the
//!   system for one position each time. It shares `app.location = {
//!   available, error? }`, never the position, which it sends only to a
//!   component its settings name, when that asks.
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

/// Why there is no position. It displays in words for an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) enum Problem {
    /// The app's main thread did not answer.
    Busy,
    /// Allowed, but the system found nothing.
    NotFound,
    /// The user, or a policy, said no.
    Refused,
    /// The user left the system's question unanswered.
    Undecided,
    /// The system tells this app nothing.
    Unavailable,
}

impl Problem {
    /// In words for the user, who clicked a button.
    pub(crate) fn for_user(self) -> &'static str {
        match self {
            Self::Refused => {
                "Location access is off. Turn it on for this app in System Settings › Privacy & Security › Location Services."
            },
            Self::Undecided => "Allow this app to use your location, then try again.",
            Self::Unavailable => "This app can't find your location here.",
            Self::Busy | Self::NotFound => "Your location wasn't found. Try again in a moment.",
        }
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Busy => "the app is busy",
            Self::NotFound => "macOS found no position; ask the user where they are",
            Self::Refused => {
                "the user does not share their location with this app (System Settings, Privacy & Security, Location Services); ask them where they are"
            },
            Self::Undecided => {
                "the user has not answered macOS's question about sharing their location; ask them where they are"
            },
            Self::Unavailable => "this app can't tell where the user is; ask them",
        })
    }
}

/// One position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fix {
    pub lat: f64,
    pub lon: f64,
    /// How far off it may be.
    pub meters: f64,
}
