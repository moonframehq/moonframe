//! Copies of chats (see `copy`), sent to someone and opened from them:
//! - `{ send_copy = chat, title?, from?, state?, to? }` writes one to `to`,
//!   the file the user just named for the sender in a save panel (`app:pick`),
//!   else into the cache `app:share` may share from, answered with its
//!   `path` and what of the chat stayed behind (`left_out`). `state` is what
//!   its window keeps (`app:window-state`);
//! - `{ read_copy = path }` says what is in one before it is opened:
//!   `title`, `from`, `created`, `messages` (how many) and `window`;
//! - `{ open_copy = path }` keeps it, answered with its id as `copy`;
//! - `{ show_copy = id }` shares what was said in it, until its sender shows
//!   another or its window closes;
//! - `{ delete_copy = id }` deletes it.
//!
//! `app.chat.copies` lists those opened: `{ id, title, from?, created,
//! opened, window, messages?, earlier? }`, `messages` (`{ who, name?, text,
//! picture? }`) for those shown, and `earlier` how many before them are
//! left out. Their windows are the mods `received:<id>`, which run confined.
//! Each is a folder beside the chats' records, `<profile>.copies/<id>`.

use {
    crate::{
        Shared,
        auto::View,
        copy::{Copy, Message, Source},
        export, lock, now_ms, place, send,
    },
    moonframe_core::entries::{Entries, RECEIVED},
    moonframe_providers::{Handle, native::Origin},
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
        thread,
    },
};

/// What a copy's file name ends with.
const EXTENSION: &str = "simple";
/// What is known of an opened copy, in its folder. No file of a copy itself
/// may have this name.
const RECORD: &str = "opened.json";
/// The most copies kept: one more is refused, as none goes by itself.
const MAX_KEPT: usize = 200;
/// Of each copy shown, the last messages, and the bytes of all their text.
const MAX_MESSAGES: usize = 200;
const MAX_TEXT: usize = 128 << 10;
/// The names of what stayed behind that an answer lists.
const MAX_LEFT_OUT: usize = 20;

#[derive(Default)]
pub(crate) struct Copies {
    folder: Option<PathBuf>,
    entries: Option<Entries>,
    /// Newest first.
    kept: Vec<Kept>,
    /// How many more are being unpacked: each has its place in `MAX_KEPT`.
    opening: usize,
    /// The copy each view shows, and what was said in those.
    views: BTreeMap<View, String>,
    shown: Vec<Shown>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Kept {
    #[serde(skip)]
    id: String,
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    created: u64,
    opened: u64,
    window: bool,
}

struct Shown {
    id: String,
    messages: Value,
    earlier: usize,
}

impl Kept {
    /// Adds its window, in `folder` with all copies, to the app, confined.
    fn host(&self, folder: &Path, entries: &Entries) {
        if self.window
            && let Err(error) = entries.add_received(&self.id, folder.join(&self.id).join("window"))
        {
            tracing::warn!("chat: the window of a copy is not shown: {error}");
        }
    }
}

impl Copies {
    /// The copies kept in `folder`, their windows added to `entries`.
    pub(crate) fn restore(folder: Option<PathBuf>, entries: Option<Entries>) -> Self {
        let mut kept: Vec<Kept> = folder
            .iter()
            .filter_map(|folder| fs::read_dir(folder).ok())
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let record = fs::read(entry.path().join(RECORD)).ok()?;
                let mut kept: Kept = serde_json::from_slice(&record).ok()?;
                kept.id = entry.file_name().into_string().ok()?;
                Some(kept)
            })
            .collect();
        kept.sort_by(|a, b| (b.opened, &b.id).cmp(&(a.opened, &a.id)));
        let copies = Self {
            folder,
            entries,
            kept,
            ..Self::default()
        };
        if let (Some(folder), Some(entries)) = (&copies.folder, &copies.entries) {
            for kept in &copies.kept {
                kept.host(folder, entries);
            }
        }
        copies
    }

    /// `app.chat.copies`.
    pub(crate) fn shared(&self) -> Value {
        self.kept
            .iter()
            .map(|kept| {
                let mut copy = json!({
                    "id": kept.id, "title": kept.title, "from": kept.from,
                    "created": kept.created, "opened": kept.opened, "window": kept.window,
                });
                if let Some(shown) = self.shown.iter().find(|shown| shown.id == kept.id) {
                    copy["messages"] = shown.messages.clone();
                    copy["earlier"] = json!(shown.earlier);
                }
                copy
            })
            .collect()
    }

    fn show(&mut self, view: View, id: &str) -> Result<Option<Value>, String> {
        if !self.shown.iter().any(|shown| shown.id == id) {
            let shown = self.said(id)?;
            self.shown.push(shown);
        }
        self.views.insert(view, id.to_owned());
        self.unshow();
        Ok(None)
    }

    /// The window `origin` closed, and shows nothing more.
    pub(crate) fn closed(&mut self, origin: Origin) {
        self.views.retain(|(window, _), _| *window != origin);
        self.unshow();
    }

    /// Lets go of what no view shows.
    fn unshow(&mut self) {
        let views = &self.views;
        self.shown
            .retain(|shown| views.values().any(|id| *id == shown.id));
    }

    /// What was said in the copy `id`.
    fn said(&self, id: &str) -> Result<Shown, String> {
        let folder = self.folder_of(id)?;
        let said = fs::read(folder.join("chat.json")).map_err(|error| error.to_string())?;
        let said: Vec<Message> =
            serde_json::from_slice(&said).map_err(|error| error.to_string())?;
        let mut room = MAX_TEXT;
        let mut last: Vec<Value> = said
            .iter()
            .rev()
            .take(MAX_MESSAGES)
            .map_while(|message| {
                room = room.checked_sub(message.text.len())?;
                Some(json!({
                    "who": message.who, "name": message.name, "text": message.text,
                    "picture": message.image.is_some(),
                }))
            })
            .collect();
        last.reverse();
        Ok(Shown {
            id: id.to_owned(),
            earlier: said.len() - last.len(),
            messages: Value::Array(last),
        })
    }

    fn delete(&mut self, id: &str) -> Result<Option<Value>, String> {
        let folder = self.folder_of(id)?;
        if let Some(entries) = &self.entries {
            entries.remove_entry(RECEIVED, id);
        }
        fs::remove_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        self.kept.retain(|kept| kept.id != id);
        self.views.retain(|_, shown| shown != id);
        self.unshow();
        Ok(None)
    }

    /// The folder of the copy `id`, which must be one of those kept: an id is
    /// never made into a path otherwise.
    fn folder_of(&self, id: &str) -> Result<PathBuf, String> {
        self.kept
            .iter()
            .find(|kept| kept.id == id)
            .and_then(|kept| Some(self.folder.as_ref()?.join(&kept.id)))
            .ok_or_else(|| "no such copy".to_owned())
    }
}

/// Does the `action` of `message`, sent by `from` of the mod `owner`. What
/// reads or writes a whole copy is done on a thread, which answers.
pub(crate) fn handle(
    shared: &Shared,
    host: &Handle,
    (from, owner): (&str, &str),
    action: &'static str,
    message: &Value,
) -> Result<Option<Value>, String> {
    let named = message.get(action).and_then(Value::as_str);
    let named = named.ok_or_else(|| format!("`{action}` is a string"))?;
    let work: Box<dyn FnOnce(&Shared) -> Result<Value, String> + Send> = match action {
        "show_copy" => {
            let view = (host.origin(), from.to_owned());
            return lock(shared).copies.show(view, named);
        },
        "delete_copy" => return lock(shared).copies.delete(named),
        "send_copy" => {
            let sent = Sent::of(shared, (from, owner), named, message)?;
            Box::new(move |_| sent.write())
        },
        _ => {
            let path = PathBuf::from(named);
            if !path.is_absolute() {
                return Err(format!("`{action}` is a whole path"));
            }
            if action == "open_copy" {
                Box::new(move |shared| open(shared, &path))
            } else {
                Box::new(move |_| Copy::read(&path).map(|copy| about(&copy)))
            }
        },
    };
    let reply = message.get("id").cloned().unwrap_or_else(|| json!(action));
    let (shared, host, from) = (shared.clone(), host.clone(), from.to_owned());
    thread::Builder::new()
        .name("chat-copy".to_owned())
        .spawn(move || {
            let mut answer = match work(&shared) {
                Ok(mut answer) => {
                    answer["ok"] = json!(true);
                    answer
                },
                Err(error) => json!({ "ok": false, "error": error }),
            };
            answer["action"] = json!(action);
            answer["reply"] = reply;
            // Listed before the shell hears it is there.
            host.wake();
            send(&host, &from, &answer);
        })
        .map_err(|error| error.to_string())?;
    Ok(None)
}

/// What a copy to send is made from, taken so the chats are not held up.
struct Sent {
    transcript: herdr_chat_protocol::Transcript,
    cwd: PathBuf,
    title: String,
    from: Option<String>,
    state: Option<Value>,
    to: PathBuf,
}

impl Sent {
    fn of(
        shared: &Shared,
        (from, owner): (&str, &str),
        id: &str,
        message: &Value,
    ) -> Result<Self, String> {
        let text = |key: &str| message.get(key).and_then(Value::as_str);
        let title = text("title").unwrap_or_default().trim();
        let to = match text("to").map(PathBuf::from) {
            Some(to) if !to.is_absolute() => return Err("`to` is a whole path".to_owned()),
            Some(to) if !moonframe_providers::take_save(from, &to) => {
                return Err(export::NOT_NAMED.to_owned());
            },
            // Without it the file would not open in the app.
            Some(to) if to.extension().is_none_or(|found| found != EXTENSION) => {
                let mut name = to.into_os_string();
                name.push(".");
                name.push(EXTENSION);
                name.into()
            },
            Some(to) => to,
            None => moonframe_packages::paths::shared()
                .join("chats")
                .join(id)
                .join(format!("{}.{EXTENSION}", export::plain_title(title))),
        };
        let state = lock(shared);
        let chat = state
            .chat(id)
            .filter(|chat| chat.owner == owner)
            .ok_or("no such chat")?;
        Ok(Self {
            transcript: chat
                .transcript
                .clone()
                .ok_or("this chat ended: resume it, then send it")?,
            cwd: PathBuf::from(&chat.cwd),
            title: title.to_owned(),
            from: text("from").map(str::to_owned),
            state: message
                .get("state")
                .filter(|state| state.is_object())
                .cloned(),
            to,
        })
    }

    fn write(self) -> Result<Value, String> {
        let home = std::env::home_dir();
        // Another chat's folder may be a whole repository.
        let window = place::is_window(&self.cwd, moonframe_providers::editable());
        let mut left_out = Source {
            title: &self.title,
            from: self.from.as_deref(),
            created: now_ms(),
            transcript: &self.transcript,
            window: window.then_some(self.cwd.as_path()),
            state: self.state.as_ref().filter(|_| window),
            home: home.as_deref(),
        }
        .write(&self.to)?;
        left_out.truncate(MAX_LEFT_OUT);
        Ok(json!({ "path": self.to, "left_out": left_out }))
    }
}

/// What the user is told of a copy before it is opened.
fn about(copy: &Copy) -> Value {
    json!({
        "title": copy.title, "from": copy.from, "created": copy.created,
        "messages": copy.messages.len(), "window": copy.has_window(),
    })
}

/// Keeps the copy at `path`, read again whole as it may have changed since
/// the user was told of it.
fn open(shared: &Shared, path: &Path) -> Result<Value, String> {
    let copy = Copy::read(path)?;
    let (folder, entries) = {
        let copies = &mut lock(shared).copies;
        // Its place is taken now: others may be opening too.
        if copies.kept.len() + copies.opening >= MAX_KEPT {
            return Err(format!(
                "{MAX_KEPT} copies are kept already: delete one first"
            ));
        }
        let folder = copies.folder.clone().ok_or("this app keeps no copies")?;
        copies.opening += 1;
        (folder, copies.entries.clone())
    };
    let kept = keep(&copy, &folder);
    if let (Ok(kept), Some(entries)) = (&kept, &entries) {
        kept.host(&folder, entries);
    }
    let mut state = lock(shared);
    state.copies.opening -= 1;
    let kept = kept?;
    let mut answer = about(&copy);
    answer["copy"] = json!(kept.id);
    state.copies.kept.insert(0, kept);
    state.dirty = true;
    Ok(answer)
}

/// Unpacks `copy` into a folder of its own in `folder`.
fn keep(copy: &Copy, folder: &Path) -> Result<Kept, String> {
    static OPENED: AtomicU64 = AtomicU64::new(0);
    let opened = now_ms();
    let kept = Kept {
        id: format!("{opened:x}-{:x}", OPENED.fetch_add(1, Ordering::Relaxed)),
        title: copy.title.clone(),
        from: copy.from.clone(),
        created: copy.created,
        opened,
        window: copy.has_window(),
    };
    let own = folder.join(&kept.id);
    let failed = |error: std::io::Error| format!("{}: {error}", own.display());
    fs::create_dir_all(folder).map_err(failed)?;
    copy.unpack(&own).map_err(failed)?;
    // Last: a folder without it is no copy.
    let record = serde_json::to_vec(&kept).map_err(|error| error.to_string())?;
    if let Err(error) = fs::write(own.join(RECORD), record) {
        let _ = fs::remove_dir_all(&own);
        return Err(failed(error));
    }
    Ok(kept)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
