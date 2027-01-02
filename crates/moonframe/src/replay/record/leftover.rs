//! Recordings of clips hold what was said, so none stays once its film is
//! made, or cannot be: not when the app quits either, nor when it crashed.

use {
    crate::replay::LOG,
    std::{
        fs::{self, File},
        io,
        path::Path,
        time::{Duration, SystemTime},
    },
};

/// What a clip's folder is called ends with.
pub(super) const CLIP: &str = "clip";
/// Between a recording that ended and the film being made of it, nobody holds
/// it: it is not left behind before this long.
const YOUNG: Duration = Duration::from_secs(60);

/// Deletes a recording; it may never have been made. Nothing else is one.
pub(in crate::replay) fn forget(folder: &Path) -> Result<(), String> {
    if !folder.exists() {
        return Ok(());
    }
    let log = folder.join(LOG);
    if !log.is_file() && fs::remove_dir(folder).is_ok() {
        return Ok(());
    }
    if !log.is_file() {
        return Err(format!("{} is not a recording", folder.display()));
    }
    fs::remove_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))
}

/// Keeps the recording in `folder` from being taken for one left behind, for
/// as long as what this gives is.
pub(in crate::replay) fn hold(folder: &Path) -> io::Result<File> {
    let log = File::open(folder.join(LOG))?;
    let _ = log.try_lock_shared();
    Ok(log)
}

/// Deletes the clips in `recordings` that nobody records or films.
pub(super) fn sweep(recordings: &Path, now: SystemTime) {
    let folders = fs::read_dir(recordings).into_iter().flatten().flatten();
    for folder in folders {
        let name = folder.file_name();
        if !name.to_string_lossy().ends_with(&format!(" {CLIP}")) || !is_left(&folder.path(), now) {
            continue;
        }
        if let Err(problem) = forget(&folder.path()) {
            tracing::warn!("{problem}");
        }
    }
}

fn is_left(folder: &Path, now: SystemTime) -> bool {
    let Ok(log) = File::open(folder.join(LOG)) else {
        return false;
    };
    let changed = log.metadata().and_then(|log| log.modified());
    let old = changed.is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > YOUNG));
    old && log.try_lock().is_ok()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, moonframe_replay::Writer, std::time::Instant};

    /// Sweeps until none of `gone` is there: a process another test starts has
    /// this one's locks too, for as long as it takes to begin.
    fn swept(recordings: &Path, now: SystemTime, gone: &[&Path]) -> bool {
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(10) {
            sweep(recordings, now);
            if gone.iter().all(|folder| !folder.exists()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn only_clips_nobody_has_are_swept() {
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str| {
            let folder = dir.path().join(name);
            fs::create_dir(&folder).unwrap();
            (Writer::create(&folder.join(LOG)).unwrap(), folder)
        };
        let (left, clip) = make("1 clip");
        let (recording, busy) = make("2 clip");
        let (done, day) = make("3 day");
        let (filmed, film) = make("4 clip");
        left.finish().unwrap();
        done.finish().unwrap();
        filmed.finish().unwrap();
        let held = hold(&film).unwrap();
        // One of now may be between its end and its film.
        sweep(dir.path(), SystemTime::now());
        assert!(clip.exists());
        let later = SystemTime::now() + YOUNG * 2;
        assert!(swept(dir.path(), later, &[&clip]));
        assert!(busy.exists() && day.exists() && film.exists());
        drop((recording, held));
        assert!(swept(dir.path(), later, &[&busy, &film]) && day.exists());
    }

    #[test]
    fn only_a_recording_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("letter"), "dear").unwrap();
        forget(dir.path()).unwrap_err();
        assert!(dir.path().join("letter").exists());
        forget(&dir.path().join("none")).unwrap();
    }
}
