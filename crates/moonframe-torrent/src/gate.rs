//! Who may send what. A mod cannot tell who sent it a message, so any mod
//! that passes a message on to the provider can be steered by another:
//! Riptide's mods send what changes torrents or settings straight from the
//! control the user clicks, never from `update`, and only the mods named in
//! provider.toml's `writers` may send it at all.
//!
//! Anyone may send what is [`open`]: what changes only the view, and
//! clearing a finished creation. Stopping is a writer's: a stopped torrent
//! stops seeding, which private trackers count against the user.
//! The provider publishes `acted = { seq, kind }` after an add, a removal,
//! a feed or a rule, so the mod that showed the dialog can close it.

use serde_json::Value;

/// The messages any mod may send.
const OPEN: &[&str] = &[
    // keep-sorted start
    "alt",
    "check",
    "check_all",
    "check_filter",
    "check_invert",
    "cmd",
    "columns",
    "ctrl",
    "dismiss",
    "filter",
    "focus",
    "fold",
    "forget_created",
    "group",
    "log_view",
    "menu",
    "page",
    "query",
    "reconnect",
    "review",
    "search_view",
    "secondary",
    "select",
    "shift",
    "sort",
    "stats_period",
    "stats_pin",
    "tab",
    // keep-sorted end
];

/// The messages whose sending a dialog waits for, to close (the palette's
/// question waits for the torrent actions).
const ACTED: &[&str] = &[
    // keep-sorted start
    "add",
    "add_peers",
    "automation",
    "ban_peers",
    "connection",
    "leak_check",
    "manage",
    "pause_all",
    "preferences",
    "reannounce",
    "recheck",
    "remove",
    "resume_all",
    "rss_add_feed",
    "rss_rule",
    "save_rule",
    "search_indexer",
    "server",
    "set_category",
    "start",
    "stats_export",
    "stop",
    "tags",
    "web_seed",
    // keep-sorted end
];

/// Whether any mod may send `message`.
pub(crate) fn open(message: &Value) -> bool {
    message
        .as_object()
        .is_some_and(|keys| keys.keys().all(|key| OPEN.contains(&key.as_str())))
}

/// The kind of action `message` is that a dialog waits for, if it is one.
pub(crate) fn acted(message: &Value) -> Option<&'static str> {
    let keys = message.as_object()?;
    ACTED.iter().copied().find(|kind| keys.contains_key(*kind))
}

/// Luau can send the same whole number as an integer or a double.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn whole(value: &Value) -> Option<u32> {
    let n = value.as_f64()?;
    (n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&n)).then_some(n as u32)
}
