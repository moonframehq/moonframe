//! The folders the user shares with a chat elsewhere, and what may be read in
//! them. A path is named from its folder (`Taxes/2025.txt`), never by where
//! that is on this computer. Links are followed first, and what they lead to
//! has to be in the folder too. Nothing hidden (`.git`, `.env`) is read or told.

use {
    super::exact::{self, About},
    serde_json::{Value, json},
    std::{
        io::{self, Read, Seek, SeekFrom},
        path::{Component, Path, PathBuf},
    },
};

/// The most of a file one call answers, in bytes, and names of a folder.
const PAGE: u64 = 100_000;
const MAX_NAMES: usize = 500;
/// The most folders a chat has.
const MAX_FOLDERS: usize = 16;

const NOT_SHARED: &str = "That is not in a folder the person shares with this chat. `list_folder` \
                          without a path names those; paths start with the folder's name.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Folder {
    pub(super) name: String,
    /// Where it is, with no link left in it.
    pub(super) path: PathBuf,
}

/// What a call asks to read: where it is, or would be, on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) path: PathBuf,
    there: bool,
}

/// Where the folder at `path`, which the user picked, really is, if it may be
/// shared. It waits on the disk, which may be one of the network.
pub(super) fn pick(path: &Path, home: Option<&Path>) -> Result<PathBuf, String> {
    let real = path.canonicalize().map_err(|error| error.to_string())?;
    if !real.is_dir() || real.to_str().is_none() {
        return Err("that is not a folder that can be shared".to_owned());
    }
    let home = home.and_then(|home| home.canonicalize().ok());
    if real.parent().is_none() || home.is_some_and(|home| home.starts_with(&real)) {
        return Err("that is all of your files: pick a folder among them".to_owned());
    }
    Ok(real)
}

/// Adds the folder `real`, as [`pick`] has it, to `folders`.
pub(super) fn add(folders: &mut Vec<Folder>, real: PathBuf) -> Result<(), String> {
    if folders.iter().any(|folder| folder.path == real) {
        return Ok(());
    }
    if folders.len() >= MAX_FOLDERS {
        return Err(format!("a chat shares at most {MAX_FOLDERS} folders"));
    }
    let name = plain(&real.file_name().unwrap_or_default().to_string_lossy());
    let taken = |name: &str| folders.iter().any(|folder| folder.name == name);
    let name = std::iter::once(name.clone())
        .chain((2..).map(|n| format!("{name} {n}")))
        .find(|name| !taken(name))
        .unwrap_or(name);
    folders.push(Folder { name, path: real });
    Ok(())
}

impl Folder {
    pub(super) fn record(&self) -> Value {
        json!({ "name": self.name, "path": self.path })
    }

    /// From [`Self::record`], with the name the chat knows it by. Whether it
    /// is still there is looked at as it is read: nothing is followed out of
    /// it even if a link took its place.
    pub(super) fn restore(record: &Value) -> Option<Self> {
        let name = record["name"].as_str().filter(|name| !name.is_empty())?;
        let path = PathBuf::from(record["path"].as_str()?);
        path.is_absolute().then(|| Self {
            name: name.to_owned(),
            path,
        })
    }
}

/// What `asked` names in one of `folders`. One that is not there is a target
/// too: whether it is, is only said once the user allowed the call.
pub(super) fn find(folders: &[Folder], asked: &str) -> Result<Target, String> {
    let refused = || NOT_SHARED.to_owned();
    if asked.chars().any(odd) {
        return Err(refused());
    }
    let mut parts = Path::new(asked).components();
    let first = match parts.next() {
        Some(Component::Normal(first)) => first.to_str().unwrap_or_default(),
        _ => return Err(refused()),
    };
    let folder = folders.iter().find(|folder| folder.name == first);
    let folder = folder.ok_or_else(refused)?;
    let rest = parts.as_path();
    if !open(rest) {
        return Err(refused());
    }
    let named = folder.path.join(rest);
    let Ok(real) = named.canonicalize() else {
        return Ok(Target {
            path: named,
            there: false,
        });
    };
    let inside = real.strip_prefix(&folder.path).is_ok_and(open);
    if !inside {
        return Err(refused());
    }
    Ok(Target {
        path: real,
        there: true,
    })
}

/// Whether `inner`, a path in a folder, only goes down, through nothing hidden.
fn open(inner: &Path) -> bool {
    inner.components().all(|part| match part {
        Component::Normal(name) => !hidden(&name.to_string_lossy()),
        _ => false,
    })
}

fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// A character that could make a path read as another.
fn odd(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// `name` with nothing in it that would not show.
fn plain(name: &str) -> String {
    name.replace(odd, "?")
}

/// The names of `folders`, as `list_folder` without a path answers.
pub(super) fn names(folders: &[Folder]) -> String {
    if folders.is_empty() {
        return "They share no folder with this chat yet. They can add one where the chat says \
                which computer it runs on."
            .to_owned();
    }
    let names = folders.iter().map(|folder| format!("{}/\n", folder.name));
    names.collect()
}

/// What is in the folder `target`, one of `folders` or in one.
pub(super) fn list(folders: &[Folder], target: &Target) -> Result<String, String> {
    if !target.there {
        return Err("There is no such folder.".to_owned());
    }
    let root = folders
        .iter()
        .find(|folder| target.path.starts_with(&folder.path))
        .ok_or_else(|| NOT_SHARED.to_owned())?;
    let read = exact::entries(&target.path).map_err(|error| error.to_string())?;
    let mut found: Vec<(bool, String)> = Vec::new();
    for (name, about) in read {
        // One that can't be asked for by its name is not told.
        if hidden(&name) || name.chars().any(odd) {
            continue;
        }
        let about = match about {
            About::Link => {
                let real = target.path.join(&name).canonicalize();
                let real = real.ok().filter(|real| {
                    let inner = real.strip_prefix(&root.path);
                    inner.is_ok_and(open)
                });
                real.map_or(About::Other, |real| exact::about(&real))
            },
            about => about,
        };
        match about {
            About::File(size) => found.push((true, format!("{name} ({size} bytes)"))),
            About::Folder => found.push((false, format!("{name}/"))),
            About::Link | About::Other => {},
        }
    }
    if found.is_empty() {
        return Ok("It is empty.".to_owned());
    }
    found.sort();
    let more = found.len().saturating_sub(MAX_NAMES);
    let mut text: String = found
        .iter()
        .take(MAX_NAMES)
        .map(|(_, name)| format!("{name}\n"))
        .collect();
    if more > 0 {
        text.push_str(&format!("and {more} more\n"));
    }
    Ok(text)
}

/// The text of the file `target` from the byte `offset`, at most [`PAGE`].
pub(super) fn read(target: &Target, offset: u64) -> Result<String, String> {
    const NO_FILE: &str = "There is no such file.";
    if !target.there {
        return Err(NO_FILE.to_owned());
    }
    let failed = |error: io::Error| error.to_string();
    let mut file = exact::file(&target.path).map_err(|error| match error.kind() {
        io::ErrorKind::PermissionDenied => failed(error),
        _ => NO_FILE.to_owned(),
    })?;
    let size = file.metadata().map_err(failed)?.len();
    file.seek(SeekFrom::Start(offset)).map_err(failed)?;
    let mut bytes = Vec::new();
    file.take(PAGE).read_to_end(&mut bytes).map_err(failed)?;
    // A page may begin or end within a letter.
    let start = match offset {
        0 => 0,
        _ => bytes
            .iter()
            .take(3)
            .take_while(|b| **b & 0xc0 == 0x80)
            .count(),
    };
    let bytes = &bytes[start..];
    let end = match std::str::from_utf8(bytes) {
        Ok(_) => bytes.len(),
        Err(error) if error.error_len().is_none() => error.valid_up_to(),
        Err(_) => return Err("That file is not text.".to_owned()),
    };
    if bytes.contains(&0) {
        return Err("That file is not text.".to_owned());
    }
    let mut text = String::from_utf8_lossy(&bytes[..end]).into_owned();
    let next = offset + (start + end) as u64;
    if next < size && end > 0 {
        text.push_str(&format!(
            "\n\n[There is more: this ends at byte {next} of {size}. Go on with offset = {next}.]"
        ));
    }
    Ok(text)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::{fs, os::unix::fs::symlink},
    };

    fn share(folders: &mut Vec<Folder>, path: &Path, home: Option<&Path>) -> Result<(), String> {
        add(folders, pick(path, home)?)
    }

    fn shared(dir: &Path) -> Vec<Folder> {
        let taxes = dir.join("Taxes");
        fs::create_dir_all(taxes.join("2025")).unwrap();
        fs::create_dir_all(taxes.join(".git")).unwrap();
        fs::write(taxes.join("2025/a.txt"), "forty two").unwrap();
        fs::write(taxes.join(".env"), "secret").unwrap();
        fs::write(taxes.join(".git/config"), "secret").unwrap();
        fs::write(dir.join("other.txt"), "secret").unwrap();
        symlink(dir.join("other.txt"), taxes.join("out.txt")).unwrap();
        symlink(taxes.join(".env"), taxes.join("env.txt")).unwrap();
        symlink(taxes.join("2025"), taxes.join("last")).unwrap();
        symlink(dir, taxes.join("up")).unwrap();
        let mut folders = Vec::new();
        share(&mut folders, &taxes, None).unwrap();
        folders
    }

    #[test]
    fn only_what_is_in_a_shared_folder_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let folders = shared(dir.path());
        let read_of = |path: &str| find(&folders, path).and_then(|target| read(&target, 0));
        assert_eq!(read_of("Taxes/2025/a.txt").unwrap(), "forty two");
        assert_eq!(read_of("Taxes/last/a.txt").unwrap(), "forty two");
        let absolute = dir.path().join("Taxes/2025/a.txt");
        for refused in [
            "",
            ".",
            "Other/a.txt",
            "Taxes/../other.txt",
            "../Taxes/2025/a.txt",
            "Taxes/out.txt",
            "Taxes/env.txt",
            "Taxes/up/other.txt",
            "Taxes/.env",
            "Taxes/.git/config",
            "Taxes/2025/a\n.txt",
            "Taxes/\u{202e}txt.a",
            absolute.to_str().unwrap(),
        ] {
            assert_eq!(read_of(refused), Err(NOT_SHARED.to_owned()), "{refused}");
        }
        // What is not there is only told once the user allowed the call.
        let gone = find(&folders, "Taxes/2026.txt").unwrap();
        assert!(!gone.there);
        assert_eq!(read(&gone, 0).unwrap_err(), "There is no such file.");
        assert!(read_of("Taxes/2025").is_err());
    }

    #[test]
    fn a_file_swapped_for_a_link_after_the_user_said_yes_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let folders = shared(dir.path());
        let file = find(&folders, "Taxes/2025/a.txt").unwrap();
        let folder = find(&folders, "Taxes/2025").unwrap();
        let year = dir.path().join("Taxes/2025");
        fs::remove_dir_all(&year).unwrap();
        let out = dir.path().join("out");
        fs::create_dir(&out).unwrap();
        fs::write(out.join("a.txt"), "secret").unwrap();
        symlink(&out, &year).unwrap();
        assert_eq!(read(&file, 0).unwrap_err(), "There is no such file.");
        assert!(list(&folders, &folder).is_err());
    }

    #[test]
    fn a_folder_tells_only_what_can_be_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let folders = shared(dir.path());
        assert_eq!(names(&folders), "Taxes/\n");
        let listed = list(&folders, &find(&folders, "Taxes").unwrap()).unwrap();
        assert_eq!(listed, "2025/\nlast/\n");
        let inner = list(&folders, &find(&folders, "Taxes/2025").unwrap()).unwrap();
        assert_eq!(inner, "a.txt (9 bytes)\n");
    }

    #[test]
    fn all_of_the_users_files_are_never_shared_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        fs::create_dir_all(home.join("a/Notes")).unwrap();
        fs::create_dir_all(home.join("b/Notes")).unwrap();
        let mut folders = Vec::new();
        for all in [Path::new("/"), dir.path(), &home, &home.join("a/..")] {
            assert!(share(&mut folders, all, Some(&home)).is_err(), "{all:?}");
        }
        assert!(share(&mut folders, &home.join("none"), Some(&home)).is_err());
        for one in ["a/Notes", "b/Notes", "a/Notes"] {
            share(&mut folders, &home.join(one), Some(&home)).unwrap();
        }
        let names: Vec<&str> = folders.iter().map(|folder| folder.name.as_str()).collect();
        assert_eq!(names, ["Notes", "Notes 2"]);
    }

    #[test]
    fn a_long_file_is_read_in_pages_and_one_that_is_no_text_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let folders = shared(dir.path());
        let page = usize::try_from(PAGE).unwrap();
        let text = format!("{}é tail", "x".repeat(page - 1));
        fs::write(dir.path().join("Taxes/long.txt"), &text).unwrap();
        let long = find(&folders, "Taxes/long.txt").unwrap();
        let first = read(&long, 0).unwrap();
        assert!(first.ends_with(&format!("Go on with offset = {}.]", PAGE - 1)));
        assert_eq!(read(&long, PAGE - 1).unwrap(), "é tail");
        assert_eq!(read(&long, PAGE).unwrap(), " tail", "within a letter");
        assert_eq!(read(&long, PAGE * 9).unwrap(), "");
        fs::write(dir.path().join("Taxes/a.bin"), [0, 159, 146, 150]).unwrap();
        let odd = find(&folders, "Taxes/a.bin").unwrap();
        assert_eq!(read(&odd, 0).unwrap_err(), "That file is not text.");
    }
}
