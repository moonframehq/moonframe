//! Where a component's movie goes: a new file in the user's Movies folder,
//! under a name made from the one it gives. What asks is drawn by code an
//! agent wrote, so it never says where, and nothing there is replaced.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};

/// The longest name kept, in characters.
const LONGEST: usize = 60;
/// The most movies of one name.
const MOST: usize = 999;

/// The path for a movie called `name`, in `folder` of the user's Movies,
/// which is made if it isn't there.
pub fn path(folder: Option<&str>, name: &str) -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or("no home folder to save the video in")?;
    free(
        &Path::new(&home)
            .join("Movies")
            .join(plain(folder.unwrap_or_default(), "Moonframe")),
        name,
    )
}

fn free(folder: &Path, name: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let name = plain(name, "Clip");
    (1..=MOST)
        .map(|n| match n {
            1 => folder.join(format!("{name}.mp4")),
            _ => folder.join(format!("{name} {n}.mp4")),
        })
        .find(|path| path.symlink_metadata().is_err())
        .ok_or_else(|| format!("{}: too many videos named {name}", folder.display()))
}

/// `name` as one plain part of a path, or `or` with nothing left of it.
fn plain(name: &str, or: &str) -> String {
    let kept: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '\'' | ',' | '(' | ')') {
                c
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = kept.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(LONGEST).collect();
    let name = name.trim();
    if name.is_empty() {
        or.to_owned()
    } else {
        name.to_owned()
    }
}

/// Shows the movie in the Finder.
pub fn show(path: &Path) {
    let mut command = Command::new("/usr/bin/open");
    command
        .arg("-R")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match command.spawn() {
        Ok(mut child) => {
            thread::spawn(move || child.wait());
        },
        Err(error) => tracing::warn!(provider = "media", "cannot show the video: {error}"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_name_never_leaves_the_folder_nor_replaces_a_movie() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Simple");
        let at = |name: &str| free(&folder, name).unwrap();
        for (name, file) in [
            ("Rent or buy?", "Rent or buy.mp4"),
            ("../../.ssh/config", "ssh config.mp4"),
            ("/etc/passwd\0", "etc passwd.mp4"),
            ("..", "Clip.mp4"),
            ("", "Clip.mp4"),
        ] {
            assert_eq!(at(name), folder.join(file), "{name}");
        }
        std::fs::write(folder.join("Clip.mp4"), "").unwrap();
        assert_eq!(at(""), folder.join("Clip 2.mp4"));
        // A link that leads nowhere is not written through either.
        #[cfg(unix)]
        std::os::unix::fs::symlink("/nowhere", folder.join("Clip 2.mp4")).unwrap();
        #[cfg(unix)]
        assert_eq!(at(""), folder.join("Clip 3.mp4"));
        assert!(
            at(&"long ".repeat(90)).to_string_lossy().len() < folder.to_string_lossy().len() + 70
        );
    }
}
