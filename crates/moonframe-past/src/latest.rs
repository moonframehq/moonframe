//! Which agents were used last, for an app that has to pick one.

use {
    crate::{
        apps::{self, Root},
        list,
    },
    std::{cmp::Reverse, path::Path},
};

/// The chats of one agent opened to find one the user had: a script may have
/// left thousands of its own.
const OPENED: usize = 200;

/// The agents with a chat of the user's on this computer, the one used last
/// first, by their names for the `chat` provider. A sub-agent's chats, a
/// script's and those of the apps on Moonframe do not count. `home` is the
/// user's home folder. It reads files, so never on the main thread.
pub fn latest(home: &Path) -> Vec<&'static str> {
    let mut used: Vec<(i64, &'static str)> = apps::roots(home)
        .iter()
        .filter_map(|root| Some((last(root)?, root.app.id())))
        .collect();
    used.sort_by_key(|(at, _)| Reverse(*at));
    used.into_iter().map(|(_, agent)| agent).collect()
}

/// When the last chat in `root` went on (Unix milliseconds).
fn last(root: &Root) -> Option<i64> {
    let mut found = apps::find(root);
    found.sort_by_key(|one| Reverse(one.updated));
    found
        .iter()
        .take(OPENED)
        .find(|one| list::shown(one).is_some())
        .map(|one| one.updated)
}
