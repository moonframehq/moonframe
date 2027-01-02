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
//! export, and pictures without what they say of where they were taken. [`Copy::read`] opens one, which anybody may have made: it takes
//! nothing but the files above, each of a bounded size, and refuses the whole
//! copy otherwise. Its window must run as a received mod, and who it is from
//! is only what it says.

// keep-sorted start
mod picture;
mod read;
mod write;
// keep-sorted end

pub use write::Source;

use {
    picture::Picture,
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
const WORKFLOW: &str = "workflow.json";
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

/// The sender supplies these explicitly. Never infer them from a chat or APP.md.
#[derive(Default)]
pub(crate) struct Extras {
    pub(crate) purpose: Option<String>,
    pub(crate) workflow: Option<String>,
}

/// Someone's chat, as a copy holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Copy {
    pub title: String,
    pub(super) purpose: Option<String>,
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
    // keep-sorted start
    Agent,
    User,
    // keep-sorted end
}

/// `simple.json`. A reader ignores fields it does not know: what an older one
/// must not open raises [`VERSION`].
#[derive(Deserialize, Serialize)]
struct Manifest {
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    purpose: Option<String>,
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
    // keep-sorted start
    Chat,
    Manifest,
    Picture(Picture),
    /// Luau of the window's.
    Source,
    State,
    Workflow,
    // keep-sorted end
}

impl Copy {
    /// Only the guarded import dialog reads this. Kept outside window/.
    pub(super) fn workflow(&self) -> Option<&str> {
        std::str::from_utf8(self.files.get(WORKFLOW)?).ok()
    }

    /// Whether it has a window, and not only a conversation.
    pub fn has_window(&self) -> bool {
        self.files.contains_key(MAIN)
    }

    /// Puts its files in the new folder `folder`, named as in the copy: its
    /// window's is `window` there. Only the user may read them. Fails when
    /// `folder` is there already.
    pub fn unpack(&self, folder: &Path) -> io::Result<()> {
        private_folder().create(folder)?;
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
                private_folder().recursive(true).create(parent)?;
            }
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(path)?.write_all(&bytes)?;
        }
        Ok(())
    }

    /// Every file of it, by name.
    fn all(&self) -> io::Result<BTreeMap<String, Vec<u8>>> {
        let mut manifest = serde_json::to_value(Manifest {
            title: self.title.clone(),
            purpose: self.purpose.clone(),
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
            WORKFLOW => return Some(Self::Workflow),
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
            Self::Workflow => 64 << 10,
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

/// Makes folders that only the user may open.
fn private_folder() -> fs::DirBuilder {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut folder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder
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
    shown(text).chars().take(MAX_LINE).collect()
}

/// [`line`] at any length.
fn shown(text: &str) -> String {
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
    words.join(" ")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
