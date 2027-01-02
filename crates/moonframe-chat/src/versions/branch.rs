//! Prompt boundaries point to immutable version files. The saved state is
//! per prompt because a user can change it without changing any files.
use {
    super::{Files, Job, Now, Window, files, publish},
    crate::{Chat, Shared, State, bang, history::branch, lock, words::is_window_cwd},
    serde::{Deserialize, Serialize},
    serde_json::Value,
    std::{
        fs,
        path::Path,
        sync::{Arc, PoisonError},
        thread,
    },
};

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

const MISSING: &str = "The window snapshot for this message is unavailable.";
fn source(state: &State, chat: &Chat) -> Option<Job> {
    let cwd = Path::new(&chat.cwd);
    let places = state.versions.places.as_ref()?;
    if chat.owner != "shell"
        || chat.host.is_some()
        || chat.closing
        || !is_window_cwd(cwd, places.mods.parent()?)
    {
        return None;
    }
    Some(Job {
        places: places.clone(),
        window: cwd.file_name()?.to_str()?.to_owned(),
        title: "Window before prompt".into(),
    })
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    fingerprint: Vec<u8>,
    version: Option<String>,
    state: Option<Value>,
}

pub(crate) struct Point {
    job: Job,
    chat: String,
    index: usize,
    snapshot: Snapshot,
}

/// Read only the version pointer and the app's snapshot before dispatch.
/// A queued prompt has no known turn boundary yet.
pub(crate) fn before(shared: &Shared, owner: &str, id: &str, msg: &Value) -> Option<Point> {
    let text = msg.get("prompt")?.as_str()?;
    if owner != "shell" || msg["checkpoint"] != true || bang::is_slash_command(text) {
        return None;
    }
    let state = lock(shared);
    let chat = state.chat(id)?;
    let job = source(&state, chat)?;
    let told = chat.told();
    if !chat.fresh
        && (super::working(chat) || told.is_none_or(|t| t.truncated || !t.queued.is_empty()))
    {
        return None;
    }
    let version = state
        .versions
        .windows
        .get(&job.window)
        .map(|w| w.current.clone());
    if msg.get("snapshot_id").is_some()
        && (version.is_none() || super::working(chat) || state.versions.keeping.contains_key(id))
    {
        return None;
    }
    let entries = told.into_iter().flat_map(|t| t.entries.iter());
    let (index, fingerprint) = branch::point(entries, text);
    Some(Point {
        job,
        chat: id.into(),
        index,
        snapshot: Snapshot {
            fingerprint,
            version,
            state: Now::of(msg).state,
        },
    })
}

/// A late reply can complete only the prompt that asked for it. Never
/// hold up prompt delivery or resend a prompt for the sake of a snapshot.
pub(crate) fn complete(shared: &Shared, owner: &str, msg: &Value) {
    let (Some(chat), Some(ticket)) = (msg["chat"].as_str(), msg["prompt_state"].as_str()) else {
        return;
    };
    let pending = lock(shared)
        .chat_mut(chat)
        .filter(|c| c.owner == owner)
        .and_then(|c| c.past.checkpoint.take_if(|(id, _)| id == ticket));
    if let Some((_, mut point)) = pending {
        point.snapshot.state = Now::of(msg).state;
        point.keep(shared);
    }
}

impl Point {
    pub(crate) fn sent(self, shared: &Shared, msg: &Value) {
        let Some(ticket) = msg["snapshot_id"].as_str() else {
            return self.keep(shared);
        };
        if let Some(chat) = lock(shared).chat_mut(&self.chat) {
            chat.past.checkpoint = Some((ticket.into(), Box::new(self)));
        }
    }

    fn keep(self, shared: &Shared) {
        let shared = Arc::clone(shared);
        thread::spawn(move || {
            if let Err(error) = self.write(&shared) {
                tracing::warn!("chat: could not save a prompt checkpoint: {error}");
            }
        });
    }

    fn write(self, shared: &Shared) -> Result<(), String> {
        let work = Arc::clone(&lock(shared).versions.work);
        let _guard = work.lock().unwrap_or_else(PoisonError::into_inner);
        if lock(shared).chat(&self.chat).is_none() {
            return Ok(());
        }
        let folder = self.job.kept().join("prompts");
        let bytes = serde_json::to_vec(&self.snapshot).map_err(|e| e.to_string())?;
        files::put(&folder.join(self.index.to_string()), &bytes).map_err(|e| e.to_string())?;
        if self.index >= super::MOST {
            let _ = fs::remove_file(folder.join((self.index - super::MOST).to_string()));
        }
        Ok(())
    }
}

pub(crate) struct Copy {
    pub(crate) history: branch::Prefix,
    pub(crate) state: Option<Value>,
    files: Option<Files>,
}

impl Copy {
    pub(crate) fn read(shared: &Shared, msg: &Value) -> Result<Self, String> {
        let id = msg["branch_from"]
            .as_str()
            .ok_or("Choose a conversation.")?;
        let before = match msg.get("before") {
            None => None,
            Some(key) => Some(key.as_str().ok_or("Choose a message.")?),
        };
        let work = Arc::clone(&lock(shared).versions.work);
        let _guard = work.lock().unwrap_or_else(PoisonError::into_inner);
        let (job, history) = {
            let state = lock(shared);
            let chat = state.chat(id).ok_or("This chat is no longer open.")?;
            let job = source(&state, chat).ok_or("Only local Simple chats can be copied.")?;
            if before.is_none()
                && (state.versions.busy(chat)
                    || state.versions.mends.writes(id)
                    || chat.waiting() > 0)
            {
                return Err("Wait for the turn to finish before duplicating this chat.".into());
            }
            (job, branch::Prefix::read(chat, before)?)
        };
        if msg["text_only"] == true {
            return Ok(Self {
                history,
                state: None,
                files: None,
            });
        }
        let Some((index, fingerprint)) = &history.point else {
            if !job.folder().symlink_metadata().is_ok_and(|m| m.is_dir()) {
                return Err("The window folder is missing or linked.".into());
            }
            return Ok(Self {
                history,
                state: Now::of(msg).state,
                files: files::read(&job.folder())?,
            });
        };
        let bytes =
            fs::read(job.kept().join("prompts").join(index.to_string())).map_err(|_| MISSING)?;
        let snap: Snapshot = serde_json::from_slice(&bytes).map_err(|_| MISSING)?;
        if snap.fingerprint != *fingerprint {
            return Err(MISSING.into());
        }
        let files = if let Some(version) = snap.version {
            let valid = lock(shared)
                .versions
                .windows
                .get(&job.window)
                .is_some_and(|w| w.list.iter().any(|v| v.id == version));
            if !valid || !version.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(MISSING.into());
            }
            Some(job.files_of(&version).map_err(|_| MISSING)?)
        } else {
            None
        };
        Ok(Self {
            history,
            state: snap.state,
            files,
        })
    }

    /// Run before the new agent starts. Never inherit a saved UI link.
    pub(crate) fn plant(&self, shared: &Shared, chat: &Chat) -> Result<(), String> {
        let Some(files) = &self.files else {
            return Ok(());
        };
        let mut job = source(&lock(shared), chat).ok_or("No new window folder.")?;
        job.title.clone_from(&self.history.title);
        let work = Arc::clone(&lock(shared).versions.work);
        let _guard = work.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Now {
            state: self.state.clone(),
            sketch: None,
        };
        let mut window = Window::default();
        job.add(&mut window, files, &job.title, &now)?;
        files::write(&job.folder(), files)?;
        lock(shared).versions.gone.remove(&job.window);
        publish(shared, &job, window)
    }
}
