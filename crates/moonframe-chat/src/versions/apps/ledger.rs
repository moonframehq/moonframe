//! Each step of an export in the saved UI's record, whole on disk before the
//! next is taken. The files' lock is held for the step only, never while an
//! app is built or a destination is read or written.

use {
    super::{
        Exported, Look, Phase,
        record::{ExportId, Pending, Reservation, Verified},
    },
    crate::{
        Shared, lock, now_ms,
        versions::{Places, Versions, one, put, saved::Saved, share},
    },
    moonframe_export::{Digest, digest},
    moonframe_player_kit::Identity,
    std::{
        fs,
        path::Path,
        sync::{Arc, Mutex, MutexGuard, PoisonError},
    },
};

/// Takes the files' lock `work`, once no export is putting the app of the
/// saved UI that `of` names in place.
pub(crate) fn settled<'a>(
    shared: &Shared,
    work: &'a Mutex<()>,
    of: impl Fn(&Versions) -> Option<String>,
) -> MutexGuard<'a, ()> {
    let over = Arc::clone(&lock(shared).versions.apps.settled);
    let held = work.lock().unwrap_or_else(PoisonError::into_inner);
    over.wait_while(held, |()| {
        let versions = &lock(shared).versions;
        of(versions).is_some_and(|id| versions.apps.publishing.contains(&id))
    })
    .unwrap_or_else(PoisonError::into_inner)
}

/// Changes the record of the saved UI `id`, on disk first.
fn change<T>(
    shared: &Shared,
    id: &str,
    then: impl FnOnce(&mut Saved, &Places) -> Result<T, String>,
) -> Result<T, String> {
    let work = Arc::clone(&lock(shared).versions.work);
    let _work = work.lock().unwrap_or_else(PoisonError::into_inner);
    if lock(shared).detached {
        // The next start reads the record and settles it.
        return Err("Simple is closing.".to_owned());
    }
    let (mut saved, places) = one(shared, id)?;
    let done = then(&mut saved, &places)?;
    saved.write(&places.mods)?;
    put(shared, &saved);
    Ok(done)
}

/// What an export is to be.
pub(super) struct Order<'a> {
    pub(super) id: &'a str,
    pub(super) revision: u64,
    pub(super) destination: &'a Path,
    pub(super) player: &'a str,
    pub(super) look: Look,
    /// As an app of its own, leaving the one there to its updates.
    pub(super) fork: bool,
}

/// An export that has its build: the saved UI it is of, and who the app is.
pub(super) struct Reserved {
    pub(super) id: String,
    pub(super) identity: Identity,
    pub(super) reservation: Reservation,
}

pub(super) fn reserve(shared: &Shared, order: Order<'_>) -> Result<Reserved, String> {
    let work = Arc::clone(&lock(shared).versions.work);
    let _work = work.lock().unwrap_or_else(PoisonError::into_inner);
    let (mut saved, _) = share::revision(shared, order.id, Some(order.revision))?;
    let places = one(shared, order.id)?.1;
    if order.fork {
        saved = Saved {
            name: order.look.title.clone(),
            created: now_ms(),
            app: None,
            ..saved
        };
    }
    let app = saved.app.get_or_insert_with(Exported::new);
    let identity = app.identity;
    let reservation = app.reserve(order.revision, order.destination, order.player, order.look)?;
    reservation.forked = order.fork;
    let reservation = reservation.clone();
    if order.fork {
        let files = one(shared, order.id)?.0.files(&places.mods)?;
        let kept = lock(shared).versions.saved.len();
        saved = saved.add(&places.mods, &files, kept)?;
        let mut state = lock(shared);
        state.versions.saved.push(saved.clone());
        state.dirty = true;
    } else {
        saved.write(&places.mods)?;
        put(shared, &saved);
    }
    Ok(Reserved {
        id: saved.id,
        identity,
        reservation,
    })
}

/// The image of `export` is made. From here the saved UI waits, until what
/// this returns is dropped.
pub(super) fn verify(
    shared: &Shared,
    id: &str,
    export: ExportId,
    digest: Digest,
) -> Result<(Verified, Publishing), String> {
    // Dropped with no lock held, also when the record is not written.
    let waiting = Publishing {
        shared: Arc::clone(shared),
        id: id.to_owned(),
    };
    let verified = change(shared, id, |saved, _| {
        let app = saved.app.as_mut().ok_or("this UI has no app")?;
        let revision = app.pending().map(|pending| pending.reservation().revision);
        if revision != Some(saved.updated) {
            return Err("This UI changed while its app was made. Preview it again.".to_owned());
        }
        let verified = app.verify(export, digest)?;
        // Under the files' lock, so no edit gets between.
        let mut state = lock(shared);
        state.versions.apps.publishing.insert(id.to_owned());
        Ok(verified)
    })?;
    Ok((verified, waiting))
}

pub(super) fn published(shared: &Shared, id: &str, export: ExportId) -> Result<(), String> {
    change(shared, id, |saved, _| {
        let app = saved.app.as_mut().ok_or("this UI has no app")?;
        app.publish(export, now_ms())
    })
}

/// Lets `export` go: its staging, its reservation, and the saved UI made for
/// it alone.
pub(super) fn retire(shared: &Shared, id: &str, export: ExportId) -> Result<(), String> {
    let gone = change(shared, id, |saved, _| {
        let app = saved.app.as_mut().ok_or("this UI has no app")?;
        let gone = app.retire(export).ok_or("that export is over already")?;
        let unused = gone.forked && app.published.is_none() && gone.revision == saved.updated;
        Ok((gone, unused))
    })?;
    let (reservation, unused) = gone;
    clean(&reservation);
    let linked = || {
        let state = lock(shared);
        let mut windows = state.versions.windows.values();
        windows.any(|window| window.saved.as_deref() == Some(id))
    };
    if unused && !linked() {
        crate::versions::delete(shared, id)?;
    }
    Ok(())
}

/// Removes what was made for `reservation` beside its destination.
pub(super) fn clean(reservation: &Reservation) {
    let Some(staging) = reservation.staging() else {
        return;
    };
    match staging.symlink_metadata() {
        Ok(found) if found.is_dir() => {},
        _ => return,
    }
    if let Err(error) = fs::remove_dir_all(&staging) {
        tracing::warn!("chat: {} is left behind: {error}", staging.display());
    }
}

/// An edit of this saved UI waits while this is there.
pub(super) struct Publishing {
    shared: Shared,
    id: String,
}

impl Drop for Publishing {
    fn drop(&mut self) {
        // With the files' lock, or one about to wait would miss it.
        let work = Arc::clone(&lock(&self.shared).versions.work);
        let _work = work.lock().unwrap_or_else(PoisonError::into_inner);
        let mut state = lock(&self.shared);
        state.versions.apps.publishing.remove(&self.id);
        state.versions.apps.settled.notify_all();
    }
}

/// Settles the exports a run before this one left. One that never had an
/// image is let go; one that had is done if its image is at the destination,
/// and else waits for the user, with the file there left alone.
pub(super) fn recover(shared: &Shared) {
    let pending: Vec<(String, Pending)> = {
        let state = lock(shared);
        let exported =
            state.versions.saved.iter().filter_map(|saved| {
                Some((saved.id.clone(), saved.app.as_ref()?.pending()?.clone()))
            });
        exported.collect()
    };
    for (id, pending) in pending {
        let done = match pending {
            Pending::Reserved(reservation) => retire(shared, &id, reservation.export),
            Pending::Verified(verified) => {
                clean(&verified.reservation);
                settle(shared, &id, &verified).map(drop)
            },
        };
        if let Err(error) = done {
            tracing::warn!("chat: an export of {id} is not settled: {error}");
        }
    }
}

/// What is at the destination of a verified export.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Found {
    /// Its image: the export is done, and noted.
    Image,
    Other,
    /// It cannot be read now.
    Unknown,
}

/// Looks for the image of `verified` at its destination, and notes that it is
/// done if it is there. It writes nothing there.
pub(super) fn settle(shared: &Shared, id: &str, verified: &Verified) -> Result<Found, String> {
    match digest(&verified.reservation.destination) {
        Ok(Some(found)) if found == verified.digest => {
            published(shared, id, verified.reservation.export)?;
            Ok(Found::Image)
        },
        Ok(_) => Ok(Found::Other),
        Err(error) => {
            tracing::info!("chat: the destination of an export is out of reach: {error}");
            Ok(Found::Unknown)
        },
    }
}

/// The export of the saved UI `id` nobody can tell the end of, unless one
/// runs now.
pub(super) fn unsure(versions: &Versions, saved: &Saved) -> Option<Verified> {
    let Pending::Verified(verified) = saved.app.as_ref()?.pending()? else {
        return None;
    };
    let runs = versions.apps.live.values().any(|live| {
        matches!(live.phase, Phase::Exporting(_)) && live.record.as_deref() == Some(&saved.id)
    });
    (!runs && !versions.apps.publishing.contains(&saved.id)).then(|| verified.clone())
}
