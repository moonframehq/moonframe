//! Shared opt-in `--agent` / `--agent-stdio` / `--agent-socket <path>`
//! attachment for Rune windows, reusing the exact protocol, privacy redaction,
//! and `ReviewBridge` / `ReviewController` engine from `moonframe`.

// keep-sorted start
#[path = "../../../moonframe/src/launch/agent/cli.rs"]
mod cli;
#[path = "../../../moonframe/src/launch/agent/discover.rs"]
mod discover;
#[path = "../../../moonframe/src/launch/agent/review.rs"]
mod review;
#[path = "../../../moonframe/src/launch/agent/session.rs"]
mod session;
// keep-sorted end

#[allow(unused_imports)]
pub use cli::{AgentConfig, AgentTransport, attach, causal_window_agent, parse_cli};
use cli::{MAX_GOAL_BYTES, current_pick};
#[allow(unused_imports)]
pub(crate) use cli::{RecordedPick, clear_pick, is_active, record_pick};
#[cfg(test)]
pub(crate) use cli::{clear_pick_for_test, connect_in_process_for_test};
#[cfg(test)]
pub(crate) fn has_pick_for_test() -> bool {
    current_pick().is_some()
}
