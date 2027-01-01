//! Prompts that bring files to a chat on another computer: each is kept until
//! its files are copied there, also while that computer is away, and the
//! prompts after it wait behind it.

use {
    super::{
        attach::{self, Goal},
        shell::{self, Fault},
    },
    crate::{Chat, Chats, Shared, State, hold, link, lock},
    herdr_chat_protocol::{Attachment, Command, CommandId},
    moonframe_providers::Handle,
    std::{
        path::Path,
        sync::Arc,
        thread,
        time::{Duration, Instant},
    },
};

/// How long after a copy that lost its computer it is tried again while the
/// chat is still connected, doubled each time, and at most.
const FIRST: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(60);

/// A prompt that waits.
#[derive(Debug)]
struct Upload {
    id: CommandId,
    command: Command,
    /// The context `start` gave, which this prompt is the first to have:
    /// another gets it if this one is never sent.
    brief: Option<String>,
}

/// The prompts of one chat that wait, in order.
#[derive(Debug, Default)]
pub(super) struct Uploads {
    queue: Vec<Upload>,
    /// The first one's files are being copied.
    busy: bool,
    /// Not tried before this, and how long the wait was.
    after: Option<(Instant, Duration)>,
}

impl Uploads {
    /// The chat was reached anew, so it is worth trying at once.
    pub(super) fn again(&mut self) {
        self.after = None;
    }
}

impl Chat {
    /// Whether `command` has to wait here: it brings files to another
    /// computer, or follows a prompt that does.
    pub(crate) fn uploads(&self, command: &Command) -> bool {
        let Command::Prompt { attachments, .. } = command else {
            return false;
        };
        self.host
            .as_ref()
            .is_some_and(|host| !attachments.is_empty() || !host.uploads.queue.is_empty())
    }

    /// Keeps `command` until its files are there, where there is room.
    pub(crate) fn upload(&mut self, id: CommandId, command: Command) -> bool {
        if self.waiting() >= hold::MAX_HELD {
            return false;
        }
        let brief = self.context.take();
        let Some(host) = &mut self.host else {
            return false;
        };
        host.uploads.queue.push(Upload { id, command, brief });
        true
    }

    /// The prompts that wait for their files.
    pub(crate) fn uploading(&self) -> impl Iterator<Item = CommandId> + '_ {
        let host = self.host.iter();
        host.flat_map(|host| host.uploads.queue.iter().map(|upload| upload.id))
    }

    /// Forgets them. The next prompt gets the context none of them brought.
    pub(crate) fn drop_uploads(&mut self) {
        let Some(host) = &mut self.host else {
            return;
        };
        let dropped = std::mem::take(&mut host.uploads).queue;
        let brief = dropped.into_iter().find_map(|upload| upload.brief);
        self.context = self.context.take().or(brief);
    }

    /// Takes the first that waits off, and gives the context it had to the
    /// next, or to the next one sent.
    fn give_up(&mut self) -> Option<CommandId> {
        let uploads = &mut self.host.as_mut()?.uploads;
        if uploads.queue.is_empty() {
            return None;
        }
        let gone = uploads.queue.remove(0);
        let Some(brief) = gone.brief else {
            return Some(gone.id);
        };
        let Some(next) = uploads.queue.first_mut() else {
            self.context = Some(brief);
            return Some(gone.id);
        };
        if let Command::Prompt { text, .. } = &mut next.command
            && moonframe_chat_view::unframe(text).0.is_none()
        {
            *text = moonframe_chat_view::frame(&brief, text);
        }
        next.brief = Some(brief);
        Some(gone.id)
    }
}

impl State {
    /// Sends the first upload of chat `id`, whose files are at `paths` there,
    /// and those after it that have none.
    fn uploaded(&mut self, id: &str, paths: Vec<String>) {
        let mut paths = Some(paths);
        loop {
            let suggests = self.suggests;
            let Some(chat) = self.chat_mut(id) else {
                return;
            };
            let Some(host) = &mut chat.host else {
                return;
            };
            let Some(first) = host.uploads.queue.first() else {
                return;
            };
            let paths = match paths.take() {
                Some(paths) => paths,
                None if files_of(&first.command).is_empty() => Vec::new(),
                None => return,
            };
            let Upload {
                id: command_id,
                command,
                ..
            } = host.uploads.queue.remove(0);
            let command = with_paths(command, paths);
            let waits = hold::waits(self, id, &command);
            let Some(chat) = self.chat_mut(id) else {
                return;
            };
            match chat.writer.as_mut() {
                // A connection that dropped answers it as it ends.
                Some(writer) if !waits && chat.held.is_empty() => {
                    link::command(writer, command_id, command, suggests);
                },
                // It had its room among those that wait already.
                _ => chat.held.push((command_id, command)),
            }
        }
    }
}

impl Chats {
    /// Copies the files of the prompts that wait to the computers that are
    /// there, each chat's on a thread.
    pub(super) fn tick_uploads(&self, host: &Handle) {
        let now = Instant::now();
        let mut state = lock(&self.state);
        let due = |chat: &mut Chat| {
            chat.writer.as_ref()?;
            if chat.startup_route() != crate::models::pin::Route::Ready {
                return None;
            }
            let uploads = &mut chat.host.as_mut()?.uploads;
            let first = uploads.queue.first()?;
            if uploads.busy || uploads.after.is_some_and(|(after, _)| now < after) {
                return None;
            }
            let job = (chat.id.clone(), first.id, files_of(&first.command));
            uploads.busy = true;
            Some(job)
        };
        let jobs: Vec<_> = state.chats.iter_mut().filter_map(due).collect();
        let jobs: Vec<_> = jobs
            .into_iter()
            .map(|(id, command, files)| (attach::goal(&state, &id), id, command, files))
            .collect();
        drop(state);
        for (goal, id, command, files) in jobs {
            let (shared, wakes, chat) = (Arc::clone(&self.state), host.clone(), id.clone());
            let copy = move || {
                let copied = match &goal {
                    Some(goal) => copy(goal, &files),
                    None => Err(Fault::Unknown),
                };
                copied_to(&shared, &wakes, &chat, command, copied);
                wakes.wake();
            };
            let spawned = thread::Builder::new()
                .name("chat-files".to_owned())
                .spawn(copy);
            if let Err(error) = spawned {
                let fault = Err(Fault::Failed(error.to_string()));
                copied_to(&self.state, host, &id, command, fault);
            }
        }
    }
}

/// Copies `files` to the chat's computer: their paths there.
fn copy(goal: &Goal, files: &[String]) -> Result<Vec<String>, Fault> {
    let machine = goal.hosts.machine(&goal.host)?;
    let copy = |file: &String| shell::copy(&machine, &goal.place, Path::new(file));
    files.iter().map(copy).collect()
}

/// After the files of the prompt `command` of chat `id` were copied, or not.
fn copied_to(
    shared: &Shared,
    host: &Handle,
    id: &str,
    command: CommandId,
    copied: Result<Vec<String>, Fault>,
) {
    let mut state = lock(shared);
    if state.detached {
        return;
    }
    let Some(on) = state.chat_mut(id).and_then(|chat| chat.host.as_mut()) else {
        return;
    };
    // The chat ended meanwhile, and answered it.
    if on.uploads.queue.first().map(|upload| upload.id) != Some(command) {
        return;
    }
    on.uploads.busy = false;
    let name = on.name.clone();
    match copied {
        Ok(paths) => {
            on.uploads.after = None;
            state.uploaded(id, paths);
        },
        Err(Fault::Away) => {
            let last = on.uploads.after.map(|(_, pause)| pause * 2);
            let pause = last.unwrap_or(FIRST).min(LONGEST);
            on.uploads.after = Some((Instant::now() + pause, pause));
        },
        Err(fault) => {
            let why = fault.told(&name);
            if let Some(command) = state.chat_mut(id).and_then(Chat::give_up) {
                state.refuse(host, command, &why);
            }
        },
    }
}

/// The files here that `command` sends.
fn files_of(command: &Command) -> Vec<String> {
    match command {
        Command::Prompt { attachments, .. } => {
            attachments.iter().map(|file| file.path.clone()).collect()
        },
        _ => Vec::new(),
    }
}

/// `command` with `paths`, on the chat's computer, for the files it sends.
fn with_paths(command: Command, paths: Vec<String>) -> Command {
    match command {
        Command::Prompt { text, origin, .. } => Command::Prompt {
            text,
            origin,
            attachments: paths.into_iter().map(|path| Attachment { path }).collect(),
        },
        command => command,
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;
