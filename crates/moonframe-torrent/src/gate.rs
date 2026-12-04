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
    "dismiss",
    "filter",
    "forget_created",
    "page",
    "query",
    "reconnect",
    "select",
    "sort",
    "tab",
    // keep-sorted end
];

/// The messages whose sending a dialog waits for, to close.
const ACTED: &[&str] = &["add", "remove", "rss_add_feed", "rss_rule"];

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
