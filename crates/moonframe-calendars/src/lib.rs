//! The user's own calendars, for the windows and agents they let read them.
//!
//! - [`native`]: the `calendars` provider. A mod asks it for a day, a week
//!   or a month and hears the events, again when they change. `app.calendars
//!   = { available, error? }` says only whether it can: every mod sees `app`,
//!   so no event is ever published there.
//! - [`mcp`]: `moonframe mcp calendars`, an MCP server over stdio with the
//!   tool `calendar_events`. The system lets the app the user allowed read
//!   them, not a program an agent runs, so the tool asks the app.
//!
//! The user is asked before a mod, or the app's agents, read any
//! (through `moonframe-connections`, where Settings shows who may), and macOS
//! asks them once for the app. Nothing is written to a calendar, and no event
//! is kept.
//!
//! macOS only, and only from an app bundle: it holds what the Calendar app
//! has, whichever service that syncs with.

// keep-sorted start
// keep-sorted start
mod answer;
mod consent;
mod events;
#[cfg(target_os = "macos")]
mod mac;
pub mod mcp;
mod provider;
mod sample;
mod worker;
// keep-sorted end
// keep-sorted end

pub use provider::{native, socket};
