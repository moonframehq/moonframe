//! Tells Claude itself which mode a chat runs in, as its own option.
//!
//! The chat program takes a new session to be in the `default` mode, which
//! asks, and sends no word of it when `default` is what was picked. Claude
//! starts in the `defaultMode` of the user's own settings instead, so where
//! that is `auto` a chat said "Ask First" and ran everything.

use serde_json::Value;

/// Claude's `--permission-mode` values, which are also its modes' ids.
const MODES: &[&str] = &["acceptEdits", "bypassPermissions", "default", "plan"];

/// The agent's own arguments for the mode the encoded `settings` pick.
/// Without one, a chat of a provider that `asks` (its `[settings]`) starts
/// asking: one continued, or whose agent's modes are not known yet.
pub(crate) fn arguments(agent: &str, settings: Option<&str>, asks: bool) -> Vec<String> {
    if agent != "claude" {
        return Vec::new();
    }
    let settings: Value = settings
        .and_then(|settings| serde_json::from_str(settings).ok())
        .unwrap_or_default();
    let picked = settings.get("mode").and_then(Value::as_str);
    let known = picked.filter(|mode| MODES.contains(mode));
    known
        .or(asks.then_some("default"))
        .map(|mode| {
            ["--", "--permission-mode", mode]
                .map(str::to_owned)
                .to_vec()
        })
        .unwrap_or_default()
}

/// Why a running chat is not handed to `agent` where the provider `asks`:
/// the program starts Claude itself then, with no options of ours, and drops
/// a mode sent meanwhile that it takes to be the one there.
pub(crate) fn refused(agent: &str, asks: bool) -> Option<String> {
    (asks && agent == "claude").then(|| {
        "Claude can't take over a chat here, as it might not ask before it acts. Start a new chat with it."
            .to_owned()
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
