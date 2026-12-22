//! Unified opt-in `--agent` / `--agent-stdio` / `--agent-socket <path>`
//! attachment for Moonframe windows.

// keep-sorted start
mod cli;
mod discover;
mod review;
mod session;
// keep-sorted end

#[allow(unused_imports)]
pub use cli::{AgentConfig, AgentTransport, attach, causal_window_agent, parse_cli};
use cli::{MAX_GOAL_BYTES, current_pick};
#[allow(unused_imports)]
pub(crate) use cli::{RecordedPick, is_active};
#[cfg(all(test, unix, feature = "markdown"))]
pub(crate) use cli::{clear_pick_for_test, connect_in_process_for_test};
#[cfg(all(test, unix, feature = "markdown"))]
pub(crate) fn has_pick_for_test() -> bool {
    current_pick().is_some()
}

/// Held by the inspector that made this pick. Windows on the same thread
/// share the latest pick, even when they show identical controls and reports.
pub(crate) struct LivePick(u64);

impl LivePick {
    pub(crate) fn record(pick: RecordedPick) -> Self {
        cli::record_pick(pick);
        Self(cli::pick_generation())
    }

    pub(crate) fn is_current(&self) -> bool {
        self.0 == cli::pick_generation()
    }
}

impl Drop for LivePick {
    fn drop(&mut self) {
        if self.is_current() {
            cli::clear_pick();
        }
    }
}
