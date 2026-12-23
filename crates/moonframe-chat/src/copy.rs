//! A copy of a chat to send to someone: `NAME.simple`, a zip with the
//! conversation, the window its agent made and what that window had saved,
//! for them to open in the same app. Unlike an export (see `export`), which
//! is everything there is for finding what went wrong, it holds only what the
//! two people would see:
//! - `simple.json`: the format's version, the title, who it says it is from;
//! - `chat.json`: what was said, without tools, thoughts, the app's brief,
//!   the session's id, or the files the user sent;
//! - `window/`: the window's `main.luau`, `style.luau`, `components/`, and
//!   pictures;
//! - `state.json`: what the window had saved, such as what is ticked;
//! - `images/`: the pictures the agent put in the conversation.
//!
//! [`Source::write`] makes one, with keys and the home folder hidden as in an
//! export. [`Copy::read`] opens one, which anybody may have made: it takes
//! nothing but the files above, each of a bounded size, and refuses the whole
//! copy otherwise. Its window must run as a received mod, and who it is from
//! is only what it says.

// keep-sorted start
mod read;
mod write;
// keep-sorted end

pub use write::Source;

use {
    serde::{Deserialize, Serialize},
    serde_json::Value,
    std::{
        collections::BTreeMap,
        fs,
        io::{self, Write as _},
        path::Path,
    },
};

/// What the manifest calls the format, and the newest version read here.
const FORMAT: &str = "simple-copy";
const VERSION: u32 = 1;

const MANIFEST: &str = "simple.json";
const CHAT: &str = "chat.json";
const STATE: &str = "state.json";
/// The window's own file, without which it has no window.
const MAIN: &str = "window/main.luau";
const WINDOW: &str = "window";
const IMAGES: &str = "images";

/// The most files in a copy, bytes of the zip, and bytes of all of them.
const MAX_FILES: usize = 256;
const MAX_ZIP: u64 = 64 << 20;
const MAX_ALL: u64 = 60 << 20;
/// The longest name of a file or folder in a copy, without its extension.
const MAX_NAME: usize = 64;
/// The longest title or person's name, in characters.
const MAX_LINE: usize = 120;

/// Someone's chat, as a copy holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Copy {
    pub title: String,
    /// Who it says it is from: anyone can write any name.
    pub from: Option<String>,
    /// When it was made, in Unix milliseconds, by the sender's clock.
    pub created: u64,
    /// The Moonframe version that made it.
    pub version: String,
    pub messages: Vec<Message>,
    /// What its window had saved.
    pub state: Option<Value>,
    /// The window's files and the pictures, by their names in the copy.
    files: BTreeMap<String, Vec<u8>>,
}

/// One thing said.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Message {
    pub who: Who,
    /// The guest who wrote it, where it was not the chat's owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Markdown; what a picture shows.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The picture's name in the copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    Agent,
    User,
}

/// `simple.json`. A reader ignores fields it does not know: what an older one
/// must not open raises [`VERSION`].
#[derive(Deserialize, Serialize)]
struct Manifest {
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    created: u64,
    moonframe: String,
}

/// What each version's manifest starts with.
#[derive(Deserialize, Serialize)]
struct Format {
    format: String,
    version: u32,
}

/// What a file in a copy may be, told by its name alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Chat,
    Manifest,
    Picture(Picture),
    /// Luau of the window's.
    Source,
    State,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Picture {
    Gif,
    Jpeg,
    Png,
    Webp,
}

impl Copy {
    /// Whether it has a window, and not only a conversation.
    pub fn has_window(&self) -> bool {
        self.files.contains_key(MAIN)
    }

    /// Puts its files in the new folder `folder`, named as in the copy: its
    /// window's is `window` there. Fails when `folder` is there already.
    pub fn unpack(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir(folder)?;
        let unpacked = self.unpack_into(folder);
        if unpacked.is_err() {
            let _ = fs::remove_dir_all(folder);
        }
        unpacked
    }

    fn unpack_into(&self, folder: &Path) -> io::Result<()> {
        for (name, bytes) in self.all()? {
            let path = folder.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?
                .write_all(&bytes)?;
        }
        Ok(())
    }

    /// Every file of it, by name.
    fn all(&self) -> io::Result<BTreeMap<String, Vec<u8>>> {
        let mut manifest = serde_json::to_value(Manifest {
            title: self.title.clone(),
            from: self.from.clone(),
            created: self.created,
            moonframe: self.version.clone(),
        })?;
        manifest["format"] = FORMAT.into();
        manifest["version"] = VERSION.into();
        let mut all = self.files.clone();
        all.insert(MANIFEST.to_owned(), serde_json::to_vec_pretty(&manifest)?);
        all.insert(CHAT.to_owned(), serde_json::to_vec_pretty(&self.messages)?);
        if let Some(state) = &self.state {
            all.insert(STATE.to_owned(), serde_json::to_vec(state)?);
        }
        Ok(all)
    }
}

impl Kind {
    /// What `name` may be in a copy; `None` for what has no place in one.
    fn of(name: &str) -> Option<Self> {
        match name {
            CHAT => return Some(Self::Chat),
            MANIFEST => return Some(Self::Manifest),
            STATE => return Some(Self::State),
            _ => {},
        }
        let (path, extension) = name.rsplit_once('.')?;
        let parts: Vec<&str> = path.split('/').collect();
        if !parts.iter().all(|part| plain(part)) {
            return None;
        }
        match (parts.as_slice(), extension) {
            ([WINDOW, "main" | "style"] | [WINDOW, "components", _], "luau") => Some(Self::Source),
            ([IMAGES, _] | [WINDOW, _] | [WINDOW, _, _], _) => {
                Picture::of(extension).map(Self::Picture)
            },
            _ => None,
        }
    }

    /// The most bytes such a file holds.
    fn limit(self) -> u64 {
        match self {
            Self::Chat => 8 << 20,
            Self::Manifest => 16 << 10,
            Self::Picture(_) => 20 << 20,
            Self::Source | Self::State => 1 << 20,
        }
    }

    /// Whether `bytes` are what such a file's name says.
    fn holds(self, bytes: &[u8]) -> bool {
        match self {
            Self::Picture(picture) => Picture::found(bytes) == Some(picture),
            _ => std::str::from_utf8(bytes).is_ok(),
        }
    }
}

impl Picture {
    fn of(extension: &str) -> Option<Self> {
        match extension {
            "gif" => Some(Self::Gif),
            "jpeg" | "jpg" => Some(Self::Jpeg),
            "png" => Some(Self::Png),
            "webp" => Some(Self::Webp),
            _ => None,
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Gif => "gif",
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
        }
    }

    /// The picture `bytes` start as.
    fn found(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [b'G', b'I', b'F', b'8', ..] => Some(Self::Gif),
            [0xff, 0xd8, 0xff, ..] => Some(Self::Jpeg),
            [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some(Self::Png),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => Some(Self::Webp),
            _ => None,
        }
    }
}

/// Whether `part` is a name that means the same on every disk: no dots, no
/// spaces, nothing hidden.
fn plain(part: &str) -> bool {
    (1..=MAX_NAME).contains(&part.len())
        && !part.starts_with('-')
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// `text` as one short line that reads as it is written: nothing in it breaks
/// the line or turns the direction of what is around it.
fn line(text: &str) -> String {
    let shown: String = text
        .chars()
        .map(|c| {
            if c.is_control() {
                ' '
            } else {
                c
            }
        })
        .filter(|c| {
            !matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{2069}' | '\u{feff}')
        })
        .collect();
    let words: Vec<&str> = shown.split_whitespace().collect();
    words.join(" ").chars().take(MAX_LINE).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
