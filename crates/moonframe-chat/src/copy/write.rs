//! Makes a copy of a chat, holding only what the person it goes to would see.

use {
    super::{
        Copy, IMAGES, Kind, MAIN, MAX_ALL, MAX_FILES, Message, WINDOW, Who, line,
        picture::{Picture, bare},
        shown,
    },
    crate::export::{clean, save, save_new},
    base64::Engine as _,
    herdr_chat_protocol::{ATTACHED, Author, EntryKind, Image, Transcript},
    serde_json::Value,
    std::{
        collections::BTreeMap,
        fs,
        io::{self, Cursor, Write as _},
        path::Path,
    },
    zip::{ZipWriter, write::SimpleFileOptions},
};

/// The files every copy has besides pictures and the window's: the manifest,
/// the conversation, the state.
const OWN: usize = 3;

/// What a copy is made from.
pub struct Source<'a> {
    pub title: &'a str,
    /// The name the user sends it under.
    pub from: Option<&'a str>,
    /// Now, in Unix milliseconds.
    pub created: u64,
    pub transcript: &'a Transcript,
    /// The folder of the window the agent made.
    pub window: Option<&'a Path>,
    /// What that window has saved.
    pub state: Option<&'a Value>,
    /// The user's home folder, whose path is hidden.
    pub home: Option<&'a Path>,
}

/// The copy's files so far, and what had to stay behind.
struct Files<'a> {
    kept: BTreeMap<String, Vec<u8>>,
    /// The bytes still free.
    left: u64,
    left_out: Vec<String>,
    home: Option<&'a Path>,
}

impl Source<'_> {
    /// Writes the copy to `to`, and says what of the chat is not in it for
    /// the user to know before sending it.
    pub fn write(&self, to: &Path) -> Result<Vec<String>, String> {
        self.write_with(to, true)
    }

    /// Like [`Self::write`], but refuses to overwrite an existing file at `to`.
    pub(crate) fn write_new(&self, to: &Path) -> Result<Vec<String>, String> {
        self.write_with(to, false)
    }

    fn write_with(&self, to: &Path, replace: bool) -> Result<Vec<String>, String> {
        let (copy, left_out) = self.copy()?;
        copy.save(to, replace)?;
        Ok(left_out)
    }

    /// A UI is the whole point of this copy. Never save an empty conversation
    /// without its window, or silently lose its code or saved values.
    pub(crate) fn write_ui(
        &self,
        to: &Path,
        replace: bool,
        extra: super::Extras,
    ) -> Result<Vec<String>, String> {
        let (mut copy, mut left_out) = self.copy()?;
        copy.purpose = extra.purpose;
        if let Some(text) = extra.workflow {
            copy.files
                .insert(super::WORKFLOW.to_owned(), text.into_bytes());
        }
        // A failed directory listing reports the directory, not its missing children.
        let missing_code = left_out.iter().any(|name| {
            matches!(name.as_str(), WINDOW | "window/components") || name.ends_with(".luau")
        });
        if !copy.has_window() || missing_code {
            return Err("Could not include the saved UI’s code.".to_owned());
        }
        if self.state.is_some() && copy.state.is_none() {
            return Err("The saved UI’s data is too large to share.".to_owned());
        }
        // Local metadata is never a window asset.
        left_out.retain(|name| name != "window/saved.json");
        copy.save(to, replace)?;
        Ok(left_out)
    }

    pub(super) fn copy(&self) -> Result<(Copy, Vec<String>), String> {
        let failed = |error: serde_json::Error| error.to_string();
        let mut files = Files {
            kept: BTreeMap::new(),
            left: MAX_ALL - Kind::Manifest.limit(),
            left_out: Vec::new(),
            home: self.home,
        };
        // What was said goes first, then the window, then pictures.
        let state = self.state.map(|state| {
            let mut state = state.clone();
            clean::value(&mut state, self.home);
            state
        });
        let state = match state {
            Some(state) => {
                let size = serde_json::to_vec(&state).map_err(failed)?.len() as u64;
                let fits = size <= Kind::State.limit();
                if fits {
                    files.left -= size;
                } else {
                    files.left_out.push("what the window saved".to_owned());
                }
                fits.then_some(state)
            },
            None => None,
        };
        files.left -= Kind::Chat.limit();
        if let Some(window) = self.window {
            files.window(window);
        }
        let messages = files.messages(self.transcript);
        let size = serde_json::to_vec_pretty(&messages).map_err(failed)?.len() as u64;
        if size > Kind::Chat.limit() {
            return Err("this conversation is too long to send".to_owned());
        }
        let copy = Copy {
            title: name(self.title, self.home),
            purpose: None,
            from: self
                .from
                .map(|from| name(from, self.home))
                .filter(|from| !from.is_empty()),
            created: self.created,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            messages,
            state,
            files: files.kept,
        };
        Ok((copy, files.left_out))
    }
}

impl Copy {
    fn save(&self, to: &Path, replace: bool) -> Result<(), String> {
        let bytes = zip(self).map_err(|error| error.to_string())?;
        // What the other side would refuse is better refused here.
        Copy::from_bytes(&bytes)?;
        let write = |mut file: fs::File| {
            file.write_all(&bytes)?;
            Ok(file)
        };
        let saved = if replace {
            save(to, write)
        } else {
            save_new(to, write)
        };
        saved.map_err(|error| {
            if !replace && error.kind() == io::ErrorKind::AlreadyExists {
                format!(
                    "{}: already exists; pick that file directly to replace it",
                    to.display()
                )
            } else {
                format!("{}: {error}", to.display())
            }
        })
    }
}

impl Files<'_> {
    /// Adds the file `name`, where it is one a copy may hold and it fits.
    fn add(&mut self, name: &str, bytes: Vec<u8>) -> bool {
        let size = bytes.len() as u64;
        let fits = Kind::of(name).is_some_and(|kind| size <= kind.limit() && kind.holds(&bytes))
            && size <= self.left
            && self.kept.len() + OWN < MAX_FILES
            && !self.kept.keys().any(|kept| kept.eq_ignore_ascii_case(name));
        if fits {
            self.left -= size;
            self.kept.insert(name.to_owned(), bytes);
        }
        fits
    }

    /// Adds the files of the window in `folder`. One with no `main.luau` is
    /// no window, and nothing of it is sent.
    fn window(&mut self, folder: &Path) {
        let main = folder.join("main.luau");
        if let Err(error) = main.symlink_metadata()
            && error.kind() == io::ErrorKind::NotFound
        {
            return;
        }
        // First, so that nothing else takes its room.
        self.file(MAIN, &main);
        if self.kept.contains_key(MAIN) {
            self.folder(WINDOW, folder, true);
        }
    }

    /// Adds the files in `folder`: none hidden, and no link followed. One that
    /// cannot be read whole stays behind whole.
    fn folder(&mut self, name: &str, folder: &Path, deeper: bool) {
        let read = fs::read_dir(folder).and_then(Iterator::collect::<io::Result<Vec<_>>>);
        let Ok(mut found) = read else {
            self.left_out.push(name.to_owned());
            return;
        };
        found.sort_by_key(fs::DirEntry::file_name);
        for entry in found {
            let file = entry.file_name().to_string_lossy().into_owned();
            let name = format!("{name}/{file}");
            if file.starts_with('.')
                || name == MAIN
                || file.eq_ignore_ascii_case(crate::versions::files::SPEC)
            {
                continue;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && deeper => self.folder(&name, &entry.path(), false),
                Ok(kind) if kind.is_file() => self.file(&name, &entry.path()),
                _ => self.left_out.push(name),
            }
        }
    }

    /// Adds the user's file `path` as `name`, or says that it stays behind.
    fn file(&mut self, name: &str, path: &Path) {
        // Looked at first, so that nothing large is read for nothing.
        let read = Kind::of(name)
            // The other files name it, so it cannot be sent as another.
            .filter(|_| clean::text(name, self.home) == name)
            .filter(|kind| {
                path.symlink_metadata()
                    .is_ok_and(|found| found.is_file() && found.len() <= kind.limit())
            })
            .and_then(|kind| Some((kind, fs::read(path).ok()?)));
        let ready = read.and_then(|(kind, bytes)| match kind {
            Kind::Picture(_) => bare(&bytes),
            _ => {
                let text = String::from_utf8(bytes).ok()?;
                Some(clean::text(&text, self.home).into_bytes())
            },
        });
        if !ready.is_some_and(|bytes| self.add(name, bytes)) {
            self.left_out.push(name.to_owned());
        }
    }

    /// What was said in `transcript`, with the agent's pictures added.
    fn messages(&mut self, transcript: &Transcript) -> Vec<Message> {
        let mut messages = Vec::new();
        let mut pictures = 0;
        for entry in &transcript.entries {
            let message = match &entry.kind {
                EntryKind::User {
                    text, files, guest, ..
                } => {
                    let said = moonframe_chat_view::unframe(text).1;
                    let (said, sent) = without_files(said, *files);
                    self.left_out.extend(sent);
                    Message {
                        who: Who::User,
                        name: guest.as_ref().map(|guest| name(&guest.name, self.home)),
                        text: self.clean(&said),
                        image: None,
                    }
                },
                EntryKind::Agent { text } => Message {
                    who: Who::Agent,
                    name: None,
                    text: self.clean(text),
                    image: None,
                },
                EntryKind::Image {
                    author: Author::Agent,
                    image,
                    caption,
                } => {
                    pictures += 1;
                    let image = self.picture(pictures, image);
                    if image.is_none() {
                        self.left_out
                            .push(format!("the agent's picture {pictures}"));
                    }
                    Message {
                        who: Who::Agent,
                        name: None,
                        text: self.clean(caption.as_deref().unwrap_or_default()),
                        image,
                    }
                },
                // A picture the user sent is one of their files.
                EntryKind::Image { .. } => {
                    self.left_out.push("a picture you sent".to_owned());
                    continue;
                },
                _ => continue,
            };
            if !message.text.is_empty() || message.image.is_some() {
                messages.push(message);
            }
        }
        messages
    }

    /// Adds the agent's picture `number`, answering with its name.
    fn picture(&mut self, number: usize, image: &Image) -> Option<String> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&image.data)
            .ok()?;
        // By what it is: the agent may have said another type.
        let extension = Picture::found(&bytes)?.extension();
        let name = format!("{IMAGES}/{number}.{extension}");
        self.add(&name, bare(&bytes)?).then_some(name)
    }

    /// `text` without the programs' notes, keys, and the home folder.
    fn clean(&self, text: &str) -> String {
        let mut value = Value::from(text);
        clean::value(&mut value, self.home);
        value.as_str().unwrap_or_default().trim().to_owned()
    }
}

/// A title or a person's name, cleaned as it will read: nothing unseen in it
/// hides a key, and none is cut short of being one.
fn name(text: &str, home: Option<&Path>) -> String {
    line(&clean::text(&shown(text), home))
}

/// `text` without the lines at its end that name the `files` sent with it,
/// and those files' names without their folders.
fn without_files(text: &str, files: usize) -> (String, Vec<String>) {
    let mut lines: Vec<&str> = text.lines().collect();
    let mut sent = Vec::new();
    for _ in 0..files {
        let Some(path) = lines.last().and_then(|line| line.strip_prefix(ATTACHED)) else {
            break;
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        sent.push(name.to_owned());
        lines.pop();
    }
    sent.reverse();
    (lines.join("\n"), sent)
}

/// `copy` as a zip.
pub(super) fn zip(copy: &Copy) -> io::Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in copy.all()? {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(&bytes)?;
    }
    Ok(zip.finish()?.into_inner())
}
