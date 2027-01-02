//! Keeps the window a turn left as a version, and has a new one checked.

use {
    super::{Now, Versions, apps, change, repair, working},
    crate::{Chat, Phase, Shared, State, lock},
    moonframe_providers::Handle,
    std::{sync::Arc, thread},
};

impl Versions {
    /// Whether the window of `chat` is its agent's: it works on it, or the last
    /// turn is still looked at, which may ask it for more. What it does is not
    /// known while there is no connection to its program.
    pub(super) fn busy(&self, chat: &Chat) -> bool {
        let unknown = matches!(chat.phase, Phase::Starting | Phase::Reconnecting);
        unknown || working(chat) || self.keeping.contains_key(&chat.id) || repair::asked(chat)
    }

    /// `app.chat.busy`: the chats whose window no repair starts on yet.
    pub(crate) fn all_busy(&self, chats: &[Chat]) -> Vec<String> {
        let busy = chats.iter().filter(|chat| self.busy(chat));
        busy.map(|chat| chat.id.clone()).collect()
    }
}

/// Keeps a version of each window whose agent's turn ended since the last
/// look. Only what changed in a chat makes it read files, and not here.
pub(crate) fn watch(shared: &Shared, host: &Handle) {
    apps::watch(shared, host);
    let mut state = lock(shared);
    if state.versions.places.is_none() {
        return;
    }
    let State {
        chats, versions, ..
    } = &mut *state;
    let mut ended = Vec::new();
    for chat in chats.iter() {
        let Some(last) = chat.transcript.as_ref().and_then(|t| t.entries.last()) else {
            continue;
        };
        if versions.looked.get(&chat.id) == Some(&last.id.0) || working(chat) {
            continue;
        }
        versions.looked.insert(chat.id.clone(), last.id.0);
        let Ok(job) = versions.job(chat) else {
            continue;
        };
        versions.keeping.insert(chat.id.clone(), last.id.0);
        ended.push((job, chat.id.clone(), last.id.0));
    }
    drop(state);
    for (job, chat, entry) in ended {
        let keeping = Keeping {
            shared: Arc::clone(shared),
            host: host.clone(),
            chat,
            entry,
        };
        let spawned = thread::Builder::new()
            .name("chat-versions".to_owned())
            .spawn(move || {
                let validate = repair::ready(&keeping);
                let kept = change(&keeping.shared, &job, &Now::default(), |_, _, files| {
                    Ok(validate.then(|| files.clone()))
                });
                match kept {
                    Ok(Some(files)) => repair::check(&keeping, &job, &files),
                    Ok(None) => {},
                    Err(error) => tracing::debug!("chat: no version kept: {error}"),
                }
            });
        if let Err(error) = spawned {
            tracing::warn!("chat: no version kept: {error}");
        }
    }
}

/// A turn whose files are being kept, until dropped.
pub(super) struct Keeping {
    pub(super) shared: Shared,
    host: Handle,
    pub(super) chat: String,
    pub(super) entry: u64,
}

impl Drop for Keeping {
    fn drop(&mut self) {
        let mut state = lock(&self.shared);
        let keeping = &mut state.versions.keeping;
        if keeping.get(&self.chat) == Some(&self.entry) {
            keeping.remove(&self.chat);
            // A repair of the window may start now: see `mends::busy`.
            state.dirty = true;
        }
        drop(state);
        self.host.wake();
    }
}
