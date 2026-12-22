//! The per-torrent options and queue moves qBittorrent's Web API names,
//! answered by the native engine: limits, share limits, download order,
//! super seeding, force start, renaming, and the queue.

use {
    super::{
        Native,
        options::{self, GLOBAL, NONE},
        routes::Form,
    },
    crate::{qbit::Failure, storage::relative},
    moonframe_libtorrent::{Move, Status, Toggle},
    std::collections::HashMap,
};

fn refused(why: &str) -> Failure {
    Failure::Refused(409, why.to_owned())
}

fn gone() -> Failure {
    crate::storage::invalid("Torrent no longer exists")
}

/// Each torrent of the form's status, by hash.
fn statuses(native: &Native, form: &Form) -> Result<HashMap<String, Status>, Failure> {
    let all: HashMap<String, Status> = native
        .engine
        .statuses()
        .into_iter()
        .filter(|s| form.hashes.contains(&s.hash))
        .map(|s| (s.hash.clone(), s))
        .collect();
    if form.hashes.iter().any(|hash| !all.contains_key(hash)) {
        return Err(gone());
    }
    Ok(all)
}

/// `torrents/setUploadLimit` or `setDownloadLimit`: `limit` in bytes a
/// second, 0 or less unlimited.
pub(super) fn limit(native: &mut Native, form: &Form, up: bool) -> Result<String, Failure> {
    let limit = form
        .field("limit")
        .parse::<i64>()
        .map_err(|_| Failure::Refused(400, "not a limit".to_owned()))?
        .clamp(0, i64::from(i32::MAX));
    let limit = i32::try_from(limit).unwrap_or(i32::MAX);
    for hash in &form.hashes {
        let mut torrent = native.options.torrent(hash);
        if up {
            torrent.up = limit;
        } else {
            torrent.down = limit;
        }
        if !native.engine.set_limits(hash, torrent.up, torrent.down) {
            return Err(gone());
        }
        native.options.edit(hash, |t| *t = torrent);
    }
    Ok(String::new())
}

/// `torrents/setShareLimits`: each limit -2 global, -1 none, or its own
/// (a ratio; minutes), and `shareLimitAction` when given. A limit set
/// again may fire again.
pub(super) fn share_limits(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let bad = || Failure::Refused(400, "not a share limit".to_owned());
    let ratio = form.field("ratioLimit").parse::<f64>().map_err(|_| bad())?;
    let minutes = |key: &str| -> Result<i64, Failure> {
        match form.field(key).as_str() {
            "" => Ok(GLOBAL),
            text => text.parse::<i64>().map_err(|_| bad()),
        }
    };
    let (seeding, inactive) = (
        minutes("seedingTimeLimit")?,
        minutes("inactiveSeedingTimeLimit")?,
    );
    #[allow(clippy::cast_precision_loss)]
    let ratio = if ratio < 0.0 && ratio != GLOBAL as f64 {
        NONE as f64
    } else {
        ratio
    };
    let clean = |n: i64| {
        if n < 0 && n != GLOBAL {
            NONE
        } else {
            n
        }
    };
    let action = form.field("shareLimitAction");
    for hash in &form.hashes {
        native.options.edit(hash, |t| {
            t.ratio = ratio;
            t.minutes = clean(seeding);
            t.inactive = clean(inactive);
            if !action.is_empty() {
                t.action = options::action(&action);
            }
            t.fired = false;
        });
    }
    Ok(String::new())
}

/// `torrents/toggleSequentialDownload`: each the other way.
pub(super) fn toggle_sequential(native: &mut Native, form: &Form) -> Result<String, Failure> {
    for (hash, status) in statuses(native, form)? {
        let on = !status.options.sequential;
        if !native.engine.set_option(&hash, Toggle::Sequential, on) {
            return Err(gone());
        }
    }
    Ok(String::new())
}

/// `torrents/toggleFirstLastPiecePrio`: each the other way, once its
/// metadata has come.
pub(super) fn toggle_first_last(native: &mut Native, form: &Form) -> Result<String, Failure> {
    statuses(native, form)?;
    for hash in &form.hashes {
        let on = !native.options.torrent(hash).first_last;
        native.first_last(hash, on);
    }
    Ok(String::new())
}

impl Native {
    /// First and last pieces first for `hash`, or not: kept, and applied
    /// now or, when its metadata has not come yet, once it has.
    pub(super) fn first_last(&mut self, hash: &str, on: bool) {
        self.options.edit(hash, |t| t.first_last = on);
        if !self.engine.set_first_last(hash, on) && on {
            self.first_last_due.push(hash.to_owned());
        }
    }

    /// Each sync: the torrents waiting for their metadata, once it comes.
    /// Removed or switched off meanwhile, a torrent leaves the list.
    pub(super) fn apply_first_last(&mut self) {
        if self.first_last_due.is_empty() {
            return;
        }
        let (engine, options) = (&mut self.engine, &self.options);
        self.first_last_due
            .retain(|hash| options.torrent(hash).first_last && !engine.set_first_last(hash, true));
    }
}

/// `torrents/setSuperSeeding` and `torrents/setForceStart`: `value`.
pub(super) fn switch(native: &mut Native, form: &Form, option: Toggle) -> Result<String, Failure> {
    let on = form.field("value") == "true";
    for hash in &form.hashes {
        if !native.engine.set_option(hash, option, on) {
            return Err(gone());
        }
    }
    Ok(String::new())
}

/// `torrents/rename`: the name shown, not its files'; empty: its own.
pub(super) fn rename(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let hash = form.field("hash");
    let name = form.field("name").trim().to_owned();
    if name.contains(['\n', '\r', '\0']) {
        return Err(Failure::Refused(400, "not a name".to_owned()));
    }
    if !native.engine.statuses().iter().any(|s| s.hash == hash) {
        return Err(gone());
    }
    native.options.edit(&hash, |t| t.name = name);
    Ok(String::new())
}

/// `torrents/renameFolder`: every file under `oldPath` to `newPath`.
pub(super) fn rename_folder(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let hash = form.field("hash");
    let (old, new) = (form.field("oldPath"), form.field("newPath"));
    if !relative(&old) || !relative(&new) {
        return Err(Failure::Refused(400, "not a folder path".to_owned()));
    }
    // A folder shared with a cross-seed would move out from under it.
    native.exclusive(std::slice::from_ref(&hash))?;
    let prefix = format!("{old}/");
    let moved: Vec<_> = native
        .engine
        .files(&hash)
        .into_iter()
        .filter_map(|f| {
            f.path
                .strip_prefix(&prefix)
                .map(|rest| (f.index, format!("{new}/{rest}")))
        })
        .collect();
    if moved.is_empty() {
        return Err(refused("no such folder"));
    }
    for (index, path) in moved {
        native
            .engine
            .rename_file(&hash, index, &path)
            .map_err(|problem| Failure::Refused(409, problem))?;
    }
    Ok(String::new())
}

/// `torrents/increasePrio`, `decreasePrio`, `topPrio`, `bottomPrio`, when
/// queueing is on. Several move together, keeping their order.
pub(super) fn queue(native: &mut Native, form: &Form, to: Move) -> Result<String, Failure> {
    if !native.options.queueing() {
        return Err(refused("Torrent queueing is not enabled"));
    }
    let mut queued: Vec<(i32, String)> = statuses(native, form)?
        .into_iter()
        .filter(|(_, s)| s.options.queue_position >= 0)
        .map(|(hash, s)| (s.options.queue_position, hash))
        .collect();
    queued.sort();
    // Up and to the bottom: first first. Down and to the top: last first.
    if matches!(to, Move::Down | Move::Top) {
        queued.reverse();
    }
    // A selected block already at the end it moves to stays: moved, each
    // would swap with the selected one beside it.
    let mut end = match to {
        Move::Up => Some(0),
        Move::Down => native
            .engine
            .statuses()
            .iter()
            .map(|s| s.options.queue_position)
            .max(),
        _ => None,
    };
    for (position, hash) in queued {
        if end == Some(position) {
            end = Some(if to == Move::Up {
                position + 1
            } else {
                position - 1
            });
            continue;
        }
        native.engine.queue_move(&hash, to);
    }
    Ok(String::new())
}
