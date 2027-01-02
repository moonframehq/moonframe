//! The disk image: the app beside a link to Applications.

use {
    crate::{Cancel, Digest, Error, Staged, at, digest},
    std::{fs, path::Path, process::Command},
    tempfile::TempDir,
};

/// A disk image that was verified, until it is published. Gone once dropped.
#[derive(Debug)]
pub struct Image {
    folder: TempDir,
    digest: Digest,
}

const FILE: &str = "app.dmg";
const HDIUTIL: &str = "/usr/bin/hdiutil";

impl Staged {
    /// Makes and verifies the image in a private folder in `out_dir`, which is
    /// on the disk it will be published to. The app must be as it was signed.
    pub fn image(&self, out_dir: &Path, cancel: &Cancel) -> Result<Image, Error> {
        cancel.tool(
            Command::new(crate::stage::CODESIGN)
                .args(["--verify", "--deep", "--strict"])
                .arg(self.app()),
        )?;
        let volume = self.volume();
        link_applications(&volume)?;
        let folder = tempfile::Builder::new()
            .prefix(".moonframe-export-")
            .tempdir_in(out_dir)
            .map_err(at(out_dir))?;
        let path = folder.path().join(FILE);
        // It mounts the image as it fills it, and could leave it so.
        cancel.whole_tool(
            Command::new(HDIUTIL)
                .args(["create", "-quiet", "-fs", "HFS+", "-format", "ULFO"])
                .arg("-volname")
                .arg(self.title())
                .arg("-srcfolder")
                .arg(&volume)
                .arg(&path),
        )?;
        cancel.tool(Command::new(HDIUTIL).args(["verify", "-quiet"]).arg(&path))?;
        // A rename must not reach the disk before what it names.
        fs::File::open(&path)
            .and_then(|file| file.sync_all())
            .map_err(at(&path))?;
        let digest = digest(&path)?.ok_or_else(|| Error::Tool {
            tool: HDIUTIL.to_owned(),
            said: "it made no image".to_owned(),
        })?;
        cancel.check()?;
        Ok(Image { folder, digest })
    }
}

#[cfg(unix)]
fn link_applications(volume: &Path) -> Result<(), Error> {
    let link = volume.join("Applications");
    match std::os::unix::fs::symlink("/Applications", &link) {
        Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => Err(at(&link)(error)),
        _ => Ok(()),
    }
}

#[cfg(not(unix))]
fn link_applications(_: &Path) -> Result<(), Error> {
    Ok(())
}

impl Image {
    pub fn path(&self) -> std::path::PathBuf {
        self.folder.path().join(FILE)
    }

    /// Of the file, for [`crate::digest`] to recognize it where it went.
    pub fn digest(&self) -> Digest {
        self.digest
    }

    /// One that no tool made, holding `bytes`.
    #[cfg(test)]
    pub(crate) fn fake(out_dir: &Path, bytes: &[u8]) -> Self {
        use {crate::digest::copy, std::io::sink};
        let folder = TempDir::new_in(out_dir).unwrap_or_else(|error| panic!("{error}"));
        let written = fs::write(folder.path().join(FILE), bytes);
        written.unwrap_or_else(|error| panic!("{error}"));
        let Ok(digest) = copy(&mut &bytes[..], &mut sink(), &Cancel::default()) else {
            panic!("nothing stops it")
        };
        Self { folder, digest }
    }
}
