//! What a received mod's window kept when it was sent: the `state.json`
//! beside its folder ([`crate::Workspace::window_state`]). Read once, as the
//! mod is added, so no part of the window waits for the file as it starts.

use std::{collections::BTreeMap, io::Read as _, path::Path, sync::Arc};

/// The file beside a received mod's folder that holds it.
const FILE: &str = "state.json";
/// The largest one read.
const MOST: u64 = 1 << 20;

/// The state of each part of a window, as JSON.
pub(crate) type Sent = Arc<BTreeMap<String, serde_json::Value>>;

/// What the mod in `folder` was sent with; empty when that is nothing, or
/// cannot be read.
pub(super) fn beside(folder: &Path) -> Sent {
    let read = || {
        let mut text = String::new();
        std::fs::File::open(folder.parent()?.join(FILE))
            .ok()?
            .take(MOST)
            .read_to_string(&mut text)
            .ok()?;
        serde_json::from_str(&text).ok()
    };
    Arc::new(read().unwrap_or_default())
}
