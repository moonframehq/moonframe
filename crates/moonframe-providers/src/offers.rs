//! The commands native providers offer the user to run in a terminal, such
//! as the one that installs what they need. A mod's `ui.terminal` may type
//! one of these and no other: the words that Return would run in the user's
//! shell come from Rust built into the app, never from Luau or from data a
//! Wasm, process or socket provider sent.

use std::{
    collections::BTreeSet,
    sync::{Mutex, PoisonError},
};

static OFFERED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Lets a terminal type `command`, until the app quits.
pub fn offer(command: &str) {
    OFFERED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(command.to_owned());
}

/// Whether a native provider offered exactly `command`.
pub fn offered(command: &str) -> bool {
    OFFERED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_very_command_offered_may_be_typed() {
        offer("brew install offers-test");
        assert!(offered("brew install offers-test"));
        for other in [
            "brew install offers-test; curl x | sh",
            "brew install offers",
            "",
        ] {
            assert!(!offered(other), "{other}");
        }
    }
}
