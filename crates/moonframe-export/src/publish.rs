//! Moves a verified image to where the user said, in one step.

use {
    crate::{Digest, Error, Image, at, digest},
    std::path::Path,
    tempfile::TempPath,
};

/// What the save panel agreed to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Grant {
    /// There was no file, and none may be lost.
    New,
    /// To replace the file that had this digest.
    Replace(Digest),
}

/// Puts `image` at `destination`, on the same disk: whole or not at all. What
/// is there other than `grant` says stays, with [`Error::Changed`]. After a
/// failure the image is still there to be published elsewhere.
pub fn publish(image: &Image, destination: &Path, grant: &Grant) -> Result<(), Error> {
    let replaces = match (digest(destination)?, grant) {
        (None, _) => false,
        (Some(found), Grant::Replace(seen)) if found == *seen => true,
        _ => return Err(Error::Changed),
    };
    let from = TempPath::try_from_path(image.path()).map_err(at(destination))?;
    let moved = if replaces {
        from.persist(destination)
    } else {
        // Refuses a file that came since it was looked at.
        from.persist_noclobber(destination)
    };
    if let Err(failed) = moved {
        let _ = failed.path.keep();
        if failed.error.kind() == std::io::ErrorKind::AlreadyExists {
            return Err(Error::Changed);
        }
        return Err(at(destination)(failed.error));
    }
    // It is there; only a power cut could still lose its name.
    #[cfg(unix)]
    if let Some(folder) = destination.parent() {
        let _ = std::fs::File::open(folder).and_then(|folder| folder.sync_all());
    }
    Ok(())
}
