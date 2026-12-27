//! Where a component's movie goes: a new file in the user's Movies folder,
//! under a name made from the one it gives. What asks is drawn by code an
//! agent wrote, so it never says where, and nothing there is replaced.

use {
    moonframe_providers::native::Origin,
    std::{
        path::{Path, PathBuf},
        process::{Command, Stdio},
        thread,
    },
};

/// The longest name kept, in characters.
const LONGEST: usize = 60;
/// The most movies of one name.
const MOST: usize = 999;

/// The most movies remembered, for all components.
const REMEMBERED: usize = 64;

/// The movies saved so far, with the window and the component of each.
#[derive(Default)]
pub struct Saved(Vec<(Origin, String, PathBuf)>);

impl Saved {
    pub fn add(&mut self, origin: Origin, from: &str, path: PathBuf) {
        if self.0.len() >= REMEMBERED {
            self.0.remove(0);
        }
        self.0.push((origin, from.to_owned(), path));
    }

    /// The last movie of `from` in that window that is there: one that
    /// failed or was cancelled left none.
    pub fn last(&self, origin: Origin, from: &str) -> Option<&Path> {
        self.0
            .iter()
            .rev()
            .filter(|(window, owner, _)| *window == origin && owner == from)
            .map(|(.., path)| path.as_path())
            .find(|path| path.is_file())
    }
}

/// The path for a movie called `name`, in `folder` of the user's Movies,
/// which is made if it isn't there.
pub fn path(folder: Option<&str>, name: &str) -> Result<PathBuf, String> {
    let folder = movies(folder).ok_or("no home folder to save the video in")?;
    free(&folder, name)
}

/// `folder` of the user's Movies, there or not.
pub fn movies(folder: Option<&str>) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let name = plain(folder.unwrap_or_default(), "Moonframe");
    Some(Path::new(&home).join("Movies").join(name))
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
    fn each_editor_shows_its_own_last_movie() {
        let dir = tempfile::tempdir().unwrap();
        let movie = |name: &str| dir.path().join(name);
        std::fs::write(movie("a.mp4"), "").unwrap();
        std::fs::write(movie("b.mp4"), "").unwrap();
        let (one, two) = (Origin::from(Some(1)), Origin::from(Some(2)));
        let mut saved = Saved::default();
        saved.add(one, "window-1/clip-editor#a", movie("a.mp4"));
        saved.add(two, "window-1/clip-editor#a", movie("b.mp4"));
        // This one failed.
        saved.add(one, "window-1/clip-editor#a", movie("gone.mp4"));
        let last = |origin, from| saved.last(origin, from).map(Path::to_owned);
        assert_eq!(last(one, "window-1/clip-editor#a"), Some(movie("a.mp4")));
        assert_eq!(last(two, "window-1/clip-editor#a"), Some(movie("b.mp4")));
        assert_eq!(last(one, "window-2/clip-editor#a"), None);
    }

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
