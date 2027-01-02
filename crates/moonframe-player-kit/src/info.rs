//! What an app says it was made from.

use {
    crate::Identity,
    serde::{Deserialize, Serialize},
};

/// The newest content format this build writes and opens.
pub const FORMAT: u32 = 1;

/// `content/export.json`. Each number moves on its own.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Info {
    pub format: u32,
    pub identity: Identity,
    pub title: String,
    /// The app's version, as About shows it.
    pub version: String,
    /// Grows with each export of one app; cancelled ones may leave gaps.
    pub build: u64,
    /// The release of the player inside.
    pub player: String,
}
