//! Copies of chats (see `copy`), sent to someone and opened from them:
//! - `{ send_copy = chat, title?, from?, state?, to? }` writes one to `to`,
//!   else into the cache `app:share` may share from, answered with its
//!   `path` and what of the chat stayed behind (`left_out`). `state` is what
//!   its window keeps (`app:window-state`);
//! - `{ read_copy = path }` says what is in one before it is opened:
//!   `title`, `from`, `created`, `messages` (how many) and `window`;
//! - `{ open_copy = path }` keeps it, answered with its id as `copy`;
//! - `{ show_copy = id }` shares what was said in it;
//! - `{ delete_copy = id }` deletes it.
//!
//! `app.chat.copies` lists those opened: `{ id, title, from?, created,
//! opened, window, messages?, earlier? }`, `messages` (`{ who, name?, text,
//! picture? }`) for those shown last, and `earlier` how many before them are
//! left out. Their windows are the mods `received:<id>`, which run confined.
//! Each is a folder beside the chats' records, `<profile>.copies/<id>`.

use {
    crate::{
        Shared,
        copy::{Copy, Message, Source},
        export, lock, now_ms, place, send_to,
    },
    moonframe_core::{
        Data,
        entries::{Entries, RECEIVED},
    },
    moonframe_providers::Handle,
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::{
        fs,
        path::{Path, PathBuf},
        sync::{
            OnceLock,
            atomic::{AtomicU64, Ordering},
        },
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
/// The most unpinned copies whose words stay cached; copies currently shown in
/// any window are kept in addition so another window never clears them.
const MAX_SHOWN: usize = 2;
/// The most windows whose displayed copies are pinned at once.
const MAX_WINDOWS: usize = 16;
const MAX_MESSAGES: usize = 200;
/// Total messages shared across all shown copies at once, keeping `app.chat`
/// well inside `MAX_ENTRIES`.
const MAX_SHOWN_MESSAGES: usize = 800;
const MAX_TEXT: usize = 128 << 10;
/// Cap any single displayed message so one long answer never crowds out the
/// rest of the conversation.
const MAX_MESSAGE_TEXT: usize = 64 << 10;
/// Trims `text` to at most `max` UTF-8 bytes with a trailing ellipsis.
fn clipped(text: &str, max: usize) -> std::borrow::Cow<'_, str> {
    if text.len() <= max {
        return std::borrow::Cow::Borrowed(text);
    }
    let ellipsis = "…";
    let mut end = max.saturating_sub(ellipsis.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end + ellipsis.len());
    out.push_str(&text[..end]);
    out.push_str(ellipsis);
    std::borrow::Cow::Owned(out)
}

/// Adds to what a chat's window (its mod's name) saved what it shows from
/// elsewhere, and says what of that stays behind.
pub type Fill = fn(&str, &mut Value) -> Vec<String>;
static FILL: OnceLock<Fill> = OnceLock::new();

/// Sets what completes the windows of copies to send, once for the app.
pub fn set_copy_fill(fill: Fill) {
    let _ = FILL.set(fill);
}

/// The names of what stayed behind that an answer lists.
const MAX_LEFT_OUT: usize = 20;

#[derive(Default)]
pub(crate) struct Copies {
    folder: Option<PathBuf>,
    entries: Option<Entries>,
    /// Newest first.
    kept: Vec<Kept>,
    /// Imports currently unpacking, reserved against [`MAX_KEPT`].
    opening: usize,
    /// The last shown first.
    shown: Vec<Shown>,
    /// Copy currently shown in each window (`origin`), most recent first.
    windows: Vec<(u64, String)>,
    /// Converted `app.chat.copies` and its publish entry count, rebuilt only
    /// when `kept`, `shown`, or `windows` changes rather than on every publish.
    cached: Option<(Data, usize)>,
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
    messages: Vec<Value>,
    earlier: usize,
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
            opening: 0,
            shown: Vec::new(),
            windows: Vec::new(),
            cached: None,
        };
        for kept in &copies.kept {
            copies.host(kept);
        }
        copies
    }

    /// Adds the window of `kept` to the app, confined.
    fn host(&self, kept: &Kept) {
        let (Some(folder), Some(entries)) = (&self.folder, &self.entries) else {
            return;
        };
        if kept.window
            && let Err(error) = entries.add_received(&kept.id, folder.join(&kept.id).join("window"))
        {
            tracing::warn!("chat: the window of a copy is not shown: {error}");
        }
    }

    /// `app.chat.copies`, converted once as copies change and reused on
    /// subsequent publishes alongside its publish entry count.
    pub(crate) fn shared_data(&mut self) -> (Data, usize) {
        if let Some((data, entries)) = &self.cached {
            return (data.clone(), *entries);
        }
        let value = self.shared();
        let entries = crate::room::values(&value);
        let data =
            moonframe_providers::from_json(&value).unwrap_or_else(|_| Data::List(Vec::new()));
        self.cached = Some((data.clone(), entries));
        (data, entries)
    }

    /// `app.chat.copies`.
    pub(crate) fn shared(&self) -> Value {
        let limit = if self.shown.is_empty() {
            MAX_MESSAGES
        } else {
            (MAX_SHOWN_MESSAGES / self.shown.len()).clamp(1, MAX_MESSAGES)
        };
        self.kept
            .iter()
            .map(|kept| {
                let mut copy = json!({
                    "id": kept.id, "title": kept.title, "from": kept.from,
                    "created": kept.created, "opened": kept.opened, "window": kept.window,
                });
                if let Some(shown) = self.shown.iter().find(|shown| shown.id == kept.id) {
                    let drop = shown.messages.len().saturating_sub(limit);
                    copy["messages"] = Value::Array(shown.messages[drop..].to_vec());
                    copy["earlier"] = json!(shown.earlier + drop);
                }
                copy
            })
            .collect()
    }

    /// Stops pinning whatever copy `origin` was showing, e.g. when that window
    /// switches back to a live chat or a new chat.
    pub(crate) fn unpin(&mut self, origin: Option<u64>) {
        let Some(window) = origin else {
            return;
        };
        let before = self.windows.len();
        self.windows.retain(|(seen, _)| *seen != window);
        if self.windows.len() != before {
            self.prune_shown();
            self.cached = None;
        }
    }

    /// The window `origin` closed: what was said in the copy it showed is let
    /// go, unless another window shows it. Whether that changed what is shared.
    pub(crate) fn closed(&mut self, origin: Option<u64>) -> bool {
        let Some(at) = self
            .windows
            .iter()
            .position(|(seen, _)| Some(*seen) == origin)
        else {
            return false;
        };
        let (_, id) = self.windows.remove(at);
        if self.windows.iter().any(|(_, shown)| *shown == id) {
            return false;
        }
        self.shown.retain(|shown| shown.id != id);
        self.cached = None;
        true
    }

    fn show(&mut self, id: &str, origin: Option<u64>) -> Result<Option<Value>, String> {
        if id.is_empty() {
            self.unpin(origin);
            return Ok(None);
        }
        if let Some(window) = origin {
            self.windows.retain(|(seen, _)| *seen != window);
            self.windows.insert(0, (window, id.to_owned()));
            self.windows.truncate(MAX_WINDOWS);
        }
        if let Some(at) = self.shown.iter().position(|shown| shown.id == id) {
            let shown = self.shown.remove(at);
            self.shown.insert(0, shown);
            self.prune_shown();
            self.cached = None;
            return Ok(None);
        }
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
                let text = clipped(&message.text, MAX_MESSAGE_TEXT);
                room = room.checked_sub(text.len())?;
                Some(json!({
                    "who": message.who, "name": message.name, "text": text,
                    "picture": message.image.is_some(),
                }))
            })
            .collect();
        last.reverse();
        self.shown.insert(0, Shown {
            id: id.to_owned(),
            earlier: said.len() - last.len(),
            messages: last,
        });
        self.prune_shown();
        self.cached = None;
        Ok(None)
    }

    /// Keeps every copy currently pinned by any window, plus up to
    /// [`MAX_SHOWN`] most recently shown unpinned copies.
    fn prune_shown(&mut self) {
        let mut unpinned = 0usize;
        let windows = &self.windows;
        self.shown.retain(|shown| {
            if windows.iter().any(|(_, id)| id == &shown.id) {
                return true;
            }
            unpinned += 1;
            unpinned <= MAX_SHOWN
        });
    }

    fn delete(&mut self, id: &str) -> Result<Option<Value>, String> {
        let folder = self.folder_of(id)?;
        fs::remove_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        if let Some(entries) = &self.entries {
            entries.remove_entry(RECEIVED, id);
        }
        self.kept.retain(|kept| kept.id != id);
        self.windows.retain(|(_, shown)| shown != id);
        self.shown.retain(|shown| shown.id != id);
        self.cached = None;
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
        "show_copy" => return lock(shared).copies.show(named, host.origin().window()),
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
                let review = from == "shell/open-copy#open";
                Box::new(move |_| {
                    let copy = Copy::read(&path)?;
                    let mut info = about(&copy);
                    if review && let Some(text) = &copy.purpose {
                        info["purpose"] = json!(text);
                    }
                    if review && let Some(text) = copy.workflow() {
                        info["attachment"] = json!(text);
                    }
                    Ok(info)
                })
            }
        },
    };
    let reply = message.get("id").cloned().unwrap_or_else(|| json!(action));
    let origin = host.origin();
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
            send_to(&host, origin, &from, &answer);
        })
        .map_err(|error| error.to_string())?;
    Ok(None)
}

/// What a copy to send is made from, taken so the chats are not held up.
struct Sent {
    transcript: herdr_chat_protocol::Transcript,
    cwd: PathBuf,
    /// Its agent runs on another computer, whose paths mean nothing here.
    there: bool,
    title: String,
    from: Option<String>,
    state: Option<Value>,
    to: PathBuf,
    /// True only when the user confirmed replacing this exact path (or when
    /// writing into our own share cache).
    replace: bool,
}

/// Only the file the user picked may be replaced.
pub(crate) fn picked(from: &str, to: PathBuf) -> Result<(PathBuf, bool), String> {
    if !to.is_absolute() {
        return Err("`to` is a whole path".to_owned());
    }
    if !moonframe_providers::take_save(from, &to) {
        return Err(export::NOT_PICKED.to_owned());
    }
    // Without it the file would not open in the app. When we append
    // `.simple`, the Save dialog did not confirm replacing that
    // different filename, so refuse to overwrite an existing file.
    if to.extension().is_none_or(|found| found != EXTENSION) {
        let mut name = to.into_os_string();
        name.push(".");
        name.push(EXTENSION);
        Ok((PathBuf::from(name), false))
    } else {
        Ok((to, true))
    }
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
        let (to, replace) = match text("to").map(PathBuf::from) {
            Some(to) => picked(from, to)?,
            None => (
                moonframe_packages::paths::shared()
                    .join("chats")
                    .join(id)
                    .join(format!("{}.{EXTENSION}", export::plain_title(title))),
                true,
            ),
        };
        let state = lock(shared);
        let chat = state
            .chat(id)
            .filter(|chat| chat.owner == owner)
            .ok_or("no such chat")?;
        Ok(Self {
            transcript: chat
                .told()
                .cloned()
                .ok_or("this chat ended: resume it, then send it")?,
            cwd: chat.window_here(),
            there: chat.host.is_some(),
            title: title.to_owned(),
            from: text("from").map(str::to_owned),
            state: message
                .get("state")
                .filter(|state| state.is_object())
                .cloned(),
            to,
            replace,
        })
    }

    fn write(mut self) -> Result<Value, String> {
        let home = std::env::home_dir();
        // Another chat's folder may be a whole repository.
        let window = (self.there && self.cwd.is_absolute())
            || place::is_window(&self.cwd, moonframe_providers::editable());
        let unfilled = if window {
            filled(FILL.get().copied(), &self.cwd, &mut self.state)
        } else {
            Vec::new()
        };
        let source = Source {
            title: &self.title,
            from: self.from.as_deref(),
            created: now_ms(),
            transcript: &self.transcript,
            window: window.then_some(self.cwd.as_path()),
            state: self.state.as_ref().filter(|_| window),
            home: home.as_deref(),
        };
        let mut left_out = if self.replace {
            source.write(&self.to)?
        } else {
            source.write_new(&self.to)?
        };
        left_out.splice(0..0, unfilled);
        left_out.truncate(MAX_LEFT_OUT);
        Ok(json!({ "path": self.to, "left_out": left_out }))
    }
}

/// Has `fill` complete the `state` of the window in `folder`.
fn filled(fill: Option<Fill>, folder: &Path, state: &mut Option<Value>) -> Vec<String> {
    let name = folder.file_name().and_then(|name| name.to_str());
    match (fill, name, state) {
        (Some(fill), Some(name), Some(state)) => fill(name, state),
        _ => Vec::new(),
    }
}

/// What the user is told of a copy before it is opened.
fn about(copy: &Copy) -> Value {
    json!({
        "title": copy.title, "from": copy.from, "created": copy.created,
        "messages": copy.messages.len(), "window": copy.has_window(),
    })
}

/// Holds one reserved import slot in [`Copies::opening`] until committed or
/// dropped on error.
struct Reservation {
    shared: Shared,
    active: bool,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if self.active {
            let copies = &mut lock(&self.shared).copies;
            copies.opening = copies.opening.saturating_sub(1);
        }
    }
}

/// Keeps the copy at `path`, read again whole as it may have changed since
/// the user was told of it.
fn open(shared: &Shared, path: &Path) -> Result<Value, String> {
    static OPENED: AtomicU64 = AtomicU64::new(0);
    let (folder, entries) = {
        let copies = &mut lock(shared).copies;
        if copies.kept.len() + copies.opening >= MAX_KEPT {
            return Err(format!(
                "{MAX_KEPT} copies are kept already: delete one first"
            ));
        }
        let folder = copies.folder.clone().ok_or("this app keeps no copies")?;
        copies.opening += 1;
        (folder, copies.entries.clone())
    };
    let mut reservation = Reservation {
        shared: shared.clone(),
        active: true,
    };
    let copy = Copy::read(path)?;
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
    fs::create_dir_all(&folder).map_err(failed)?;
    copy.unpack(&own).map_err(failed)?;
    // Last: a folder without it is no copy.
    let record = serde_json::to_vec(&kept).map_err(|error| error.to_string())?;
    if let Err(error) = fs::write(own.join(RECORD), record) {
        let _ = fs::remove_dir_all(&own);
        return Err(failed(error));
    }
    if kept.window
        && let Some(entries) = &entries
        && let Err(error) = entries.add_received(&kept.id, own.join("window"))
    {
        tracing::warn!("chat: the window of a copy is not shown: {error}");
    }
    let mut answer = about(&copy);
    answer["copy"] = json!(kept.id);
    let mut state = lock(shared);
    state.copies.kept.insert(0, kept);
    state.copies.opening = state.copies.opening.saturating_sub(1);
    state.copies.cached = None;
    reservation.active = false;
    state.dirty = true;
    Ok(answer)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
