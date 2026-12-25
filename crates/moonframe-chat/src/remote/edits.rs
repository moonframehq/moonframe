//! An agent on another computer changes its own window without asking, as one
//! here does (see `own`). Its edit is let through once that computer said that
//! no file it names is a link: one could lead to any file there. All else, and
//! what can't be looked at, waits on the user.
//!
//! The agent writes after that look, so a program it left running there could
//! put a link in between. That reaches files of that computer only, which such
//! a program can write as it is.

use {
    super::{attach, scripts},
    crate::{
        Phase, Shared, State, link, lock,
        own::{self, Edit},
    },
    herdr_chat_protocol::CommandId,
    moonframe_providers::Handle,
    std::{sync::Arc, thread},
};

/// The most the look says.
const SAID: u64 = 1 << 10;

/// The edits asked for since the last call, by chat; they count as looked at.
pub(super) fn due(state: &mut State) -> Vec<(String, Edit)> {
    if !state.builds {
        return Vec::new();
    }
    let mut due = Vec::new();
    #[cfg(unix)]
    let scheduler = &state.scheduler;
    for chat in &mut state.chats {
        let (Some(host), Some(transcript)) = (&mut chat.host, &chat.transcript) else {
            continue;
        };
        if chat.phase != Phase::Live || chat.closing || transcript.permissions.is_empty() {
            continue;
        }
        #[cfg(unix)]
        if scheduler.suppresses_approvals(&chat.id) {
            continue;
        }
        for edit in own::edits_there(transcript, &chat.cwd) {
            if !host.looked.contains(&edit.permission) {
                host.looked.push(edit.permission);
                due.push((chat.id.clone(), edit));
            }
        }
    }
    due
}

/// Looks at the files of `edit`, which chat `id` asks for, on a thread, and
/// allows it if they are its window's.
pub(super) fn look(shared: &Shared, host: &Handle, id: String, edit: Edit) {
    let (worker, wakes) = (Arc::clone(shared), host.clone());
    let spawned = thread::Builder::new()
        .name("chat-edit".to_owned())
        .spawn(move || {
            let goal = attach::goal(&lock(&worker), &id);
            let Some(goal) = goal else {
                return;
            };
            let said = goal
                .hosts
                .machine(&goal.host)
                .and_then(|machine| machine.run(&scripts::plain(&goal.place, &edit.paths), SAID));
            match said {
                Ok(said) if said == b"plain\n" => allow(&mut lock(&worker), &id, edit),
                Ok(_) => {},
                Err(fault) => tracing::warn!("chat: an edit elsewhere waits on the user: {fault}"),
            }
            wakes.wake();
        });
    if let Err(error) = spawned {
        tracing::warn!("chat: an edit elsewhere waits on the user: {error}");
    }
}

/// Allows `edit`, if chat `id` still asks for just that.
fn allow(state: &mut State, id: &str, edit: Edit) {
    #[cfg(unix)]
    if state.scheduler.suppresses_approvals(id) {
        return;
    }
    let Some(chat) = state.chat_mut(id) else {
        return;
    };
    let (Some(transcript), Some(writer)) = (&chat.transcript, &mut chat.writer) else {
        return;
    };
    if writer.answered.contains(&edit.permission)
        || !own::edits_there(transcript, &chat.cwd).contains(&edit)
    {
        return;
    }
    writer.answered.push(edit.permission);
    if !link::command(writer, CommandId::random(), edit.answer, false)
        && let Some(line) = chat.writer.take()
    {
        line.close();
    }
}
