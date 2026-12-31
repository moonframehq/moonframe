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
const OPENED: usize = 2000;

/// The agents with a chat of the user's on this computer, the one used last
/// first, by their names for the `chat` provider. A sub-agent's chats, those
/// of `codex exec` and `claude -p`, and those of the apps on Moonframe do not
/// count. `home` is the user's home folder.
///
/// Nobody asked to see these chats, so it keeps only when each was had, where,
/// and by whom. It reads files, so never on the main thread.
pub fn latest(home: &Path) -> Vec<&'static str> {
    let mut used: Vec<(i64, &'static str)> = apps::roots(home)
        .iter()
        .filter_map(|root| Some((last(root, OPENED)?, root.app.id())))
        .collect();
    used.sort_by_key(|(at, _)| Reverse(*at));
    used.into_iter().map(|(_, agent)| agent).collect()
}

/// When the last chat in `root` went on (Unix milliseconds). With none among
/// the `most` newest but older ones left, when the last of those opened did:
/// the user's own may be next, and the agent does run here.
pub(crate) fn last(root: &Root, most: usize) -> Option<i64> {
    let mut found = apps::find(root);
    found.sort_by_key(|one| Reverse(one.updated));
    let (opened, left) = found.split_at(most.min(found.len()));
    opened
        .iter()
        .find(|one| apps::cwd(one).is_some_and(|cwd| !list::own(&cwd)))
        .or_else(|| opened.last().filter(|_| !left.is_empty()))
        .map(|one| one.updated)
}
