//! Opens a copy, which may have been made to do harm: everything it says
//! about itself is checked before it is used, and one wrong file refuses all.

use {
    super::{
        CHAT, Copy, FORMAT, Format, Kind, MANIFEST, MAX_ALL, MAX_FILES, MAX_ZIP, Manifest, Message,
        STATE, VERSION, line,
    },
    serde::de::DeserializeOwned,
    std::{
        collections::{BTreeMap, HashSet},
        fs,
        io::{Cursor, Read as _},
        path::Path,
    },
    zip::{
        ZipArchive,
        read::{ArchiveOffset, Config},
    },
};

type Zip<'a> = ZipArchive<Cursor<&'a [u8]>>;

/// The record a zip ends with, without a comment, and what comes before it
/// where the zip is of the larger kind.
const END: usize = 22;
const LARGE: usize = 20;

const BROKEN: &str = "this copy is damaged, or is not one";
const TOO_MANY: &str = "this copy has too many files to open";

impl Copy {
    /// Reads the copy at `path`; the error is for the user to read.
    pub fn read(path: &Path) -> Result<Self, String> {
        let failed = |error: std::io::Error| format!("{}: {error}", path.display());
        // Not a pipe or a device, which may never end.
        if !fs::metadata(path).map_err(failed)?.is_file() {
            return Err(format!("{}: not a file", path.display()));
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .map_err(failed)?
            .take(MAX_ZIP + 1)
            .read_to_end(&mut bytes)
            .map_err(failed)?;
        Self::from_bytes(&bytes)
    }

    pub(super) fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_ZIP {
            return Err("this copy is too large to open".to_owned());
        }
        count(bytes)?;
        let config = Config {
            archive_offset: ArchiveOffset::Known(0),
        };
        let mut zip = Zip::with_config(config, Cursor::new(bytes)).map_err(broken)?;
        if zip.len() > MAX_FILES {
            return Err(TOO_MANY.to_owned());
        }
        // First, as a newer version may hold what is refused below.
        let manifest = manifest(&mut zip)?;
        // No name twice, none that differs between the zip's two lists of
        // them, and no bytes used by two files.
        zip.validate_header_consistency().map_err(broken)?;
        let mut files = files(&mut zip)?;
        let messages: Vec<Message> = json(&files.remove(CHAT).ok_or(BROKEN)?)?;
        files.remove(MANIFEST);
        let state = files.remove(STATE).map(|state| json(&state)).transpose()?;
        let copy = Self {
            title: line(&manifest.title),
            purpose: manifest.purpose,
            from: manifest
                .from
                .map(|from| line(&from))
                .filter(|from| !from.is_empty()),
            created: manifest.created,
            version: line(&manifest.moonframe),
            messages: messages
                .into_iter()
                .map(|message| Message {
                    name: message.name.map(|name| line(&name)),
                    ..message
                })
                .collect(),
            state,
            files,
        };
        copy.whole()?;
        Ok(copy)
    }

    /// Whether its parts are all there.
    fn whole(&self) -> Result<(), String> {
        let missing = self
            .messages
            .iter()
            .filter_map(|message| message.image.as_deref())
            .any(|image| !image.starts_with("images/") || !self.files.contains_key(image));
        let headless =
            !self.has_window() && self.files.keys().any(|name| name.starts_with("window/"));
        if let Some(text) = &self.purpose
            && (!self.has_window()
                || !self.messages.is_empty()
                || text.chars().count() > 512
                || text.chars().any(char::is_control))
        {
            return Err(BROKEN.into());
        }
        if let Some(text) = self.workflow() {
            if !self.has_window() || !self.messages.is_empty() || text.is_empty() {
                return Err(BROKEN.into());
            }
            #[cfg(unix)]
            crate::workflow::portable::validate(text)?;
        }
        if missing || headless {
            return Err(BROKEN.to_owned());
        }
        Ok(())
    }
}

/// Refuses a zip that lists too many files before the list is read, which
/// takes far more memory than the list does. One of the larger kind counts
/// them elsewhere, and no copy needs it.
///
/// The list must end where this last record starts. Otherwise the zip library
/// may take an earlier record in its place, whose count is not checked here.
fn count(bytes: &[u8]) -> Result<(), String> {
    let at = bytes.len().checked_sub(END).ok_or(BROKEN)?;
    let (before, end) = bytes.split_at(at);
    let large = before
        .len()
        .checked_sub(LARGE)
        .is_some_and(|at| before[at..].starts_with(b"PK\x06\x07"));
    if large || !end.starts_with(b"PK\x05\x06") || end[20..] != [0, 0] {
        return Err(BROKEN.to_owned());
    }
    let number = |at: usize| usize::from(u16::from_le_bytes([end[at], end[at + 1]]));
    let long = |at: usize| u32::from_le_bytes([end[at], end[at + 1], end[at + 2], end[at + 3]]);
    let (size, start) = (u64::from(long(12)), u64::from(long(16)));
    let listed = usize::try_from(start)
        .ok()
        .and_then(|start| before.get(start..))
        .is_some_and(|list| list.starts_with(b"PK\x01\x02") && list.len() as u64 == size);
    // Neither spread over several disks nor counted two ways.
    if !listed || number(4) != 0 || number(6) != 0 || number(8) != number(10) {
        return Err(BROKEN.to_owned());
    }
    if number(10) > MAX_FILES {
        return Err(TOO_MANY.to_owned());
    }
    Ok(())
}

fn manifest(zip: &mut Zip<'_>) -> Result<Manifest, String> {
    let at = zip.index_for_name(MANIFEST).ok_or(BROKEN)?;
    let bytes = file(zip, at, Kind::Manifest)?;
    let format: Format = json(&bytes)?;
    if format.format != FORMAT || format.version == 0 {
        return Err(BROKEN.to_owned());
    }
    if format.version > VERSION {
        return Err("a newer version made this copy: update this app to open it".to_owned());
    }
    json(&bytes)
}

/// Every file in `zip`, each one that a copy may hold.
fn files(zip: &mut Zip<'_>) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    let mut names = HashSet::new();
    let mut left = MAX_ALL;
    for at in 0..zip.len() {
        let name = zip.by_index_raw(at).map_err(broken)?.name_raw().to_vec();
        // The bytes themselves: a zip can hold a second name to show.
        let name = String::from_utf8(name).map_err(broken)?;
        let kind = Kind::of(&name)
            .ok_or_else(|| format!("this copy holds what has no place in one: {name:?}"))?;
        // One file to a disk that does not tell cases apart.
        if !names.insert(name.to_ascii_lowercase()) {
            return Err(BROKEN.to_owned());
        }
        let bytes = file(zip, at, kind)?;
        left = left
            .checked_sub(bytes.len() as u64)
            .ok_or("this copy is too large to open")?;
        files.insert(name, bytes);
    }
    Ok(files)
}

/// The file `at` in `zip`, which is no larger than its `kind` may be whatever
/// the zip says of it.
fn file(zip: &mut Zip<'_>, at: usize, kind: Kind) -> Result<Vec<u8>, String> {
    let file = zip.by_index(at).map_err(broken)?;
    if !file.is_file() || file.encrypted() {
        return Err(BROKEN.to_owned());
    }
    let mut bytes = Vec::new();
    file.take(kind.limit() + 1)
        .read_to_end(&mut bytes)
        .map_err(broken)?;
    if bytes.len() as u64 > kind.limit() {
        return Err("this copy holds a file that is too large to open".to_owned());
    }
    if !kind.holds(&bytes) {
        return Err(BROKEN.to_owned());
    }
    Ok(bytes)
}

fn json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    serde_json::from_slice(bytes).map_err(broken)
}

fn broken(error: impl std::fmt::Display) -> String {
    tracing::debug!("chat: a copy refused: {error}");
    BROKEN.to_owned()
}
