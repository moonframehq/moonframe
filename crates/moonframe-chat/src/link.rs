//! The connection to one chat program: a thread that greets it, keeps the
//! transcript in step with its changes, and comes back after a drop with
//! the cursor it reached, so only what it missed is sent again.

use {
    crate::{
        Chat, Phase, Shared,
        connection::{self, Line},
        earlier, history, lock, own, program, send,
        versions::repair,
    },
    herdr_chat_protocol::{
        Agent, Change, ClientKind, ClientMessage, Command, CommandId, EndpointId, ServerMessage,
        VERSION, read_frame, write_frame,
    },
    moonframe_providers::Handle,
    serde_json::json,
    sheprd_client::private_endpoint::Reader,
    std::{
        io::{self, Read},
        path::Path,
        thread,
        time::Duration,
    },
};

/// How long a chat that dropped is tried again before it counts as ended.
const RETRIES: u32 = 50;
const RETRY: Duration = Duration::from_millis(200);

/// Attaches to the chat `id` at `endpoint` on a thread of its own.
pub(crate) fn attach(shared: Shared, host: Handle, id: String, endpoint: EndpointId) {
    let spawned = thread::Builder::new()
        .name(format!("chat-{id}"))
        .spawn(move || run(&shared, &host, &id, &endpoint));
    if let Err(error) = spawned {
        tracing::warn!("chat: cannot attach: {error}");
    }
}

fn run(shared: &Shared, host: &Handle, id: &str, endpoint: &EndpointId) {
    let Some(address) = program::endpoint::address(endpoint) else {
        return;
    };
    run_with(
        shared,
        host,
        id,
        &address,
        connection::connect,
        connection::listens,
    );
}

fn run_with(
    shared: &Shared,
    host: &Handle,
    id: &str,
    address: &Path,
    mut connect: impl FnMut(&Path) -> io::Result<(Reader, Line)>,
    mut listens: impl FnMut(&Path) -> bool,
) {
    let mut failures = 0;
    loop {
        if closing(shared, id) {
            return;
        }
        let connected = connect(address);
        // After an unclean shutdown a Unix socket path can outlive its
        // listener. Resolve the first attach and any simultaneous wake under
        // one lock. Never turn an ordinary mid-chat disconnect into a resume.
        {
            let mut state = lock(shared);
            if state.setup.checking_moltis.remove(id)
                && connected.as_ref().is_err_and(|e| {
                    matches!(
                        e.kind(),
                        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                    )
                })
                && let Some(chat) = state.chat_mut(id)
            {
                chat.phase = Phase::Ended(crate::wake::ASLEEP.into());
                chat.pid = None;
                chat.endpoint = None;
                chat.drop_waiting();
                state.settle(host, id, crate::wake::ASLEEP);
                state.unsaved = true;
                state.touch(id);
                drop(state);
                host.wake();
                return;
            }
        }
        let ended = match connected {
            Ok(stream) => {
                failures = 0;
                session(shared, host, id, stream)
            },
            // Another user owns the endpoint (for example a rebound Windows
            // named pipe): stop immediately rather than probing it again.
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => true,
            Err(_) => {
                failures += 1;
                false
            },
        };
        let gone = ended || !listens(address) || failures > RETRIES;
        if !dropped(shared, host, id, gone.then_some("the chat program ended")) {
            return;
        }
        thread::sleep(RETRY);
    }
}

/// After the connection of chat `id` dropped, or could not be made: answers
/// what was sent over it, and whether to connect again. It is not when the
/// chat's program `ended`, or the chat is wanted no more.
pub(crate) fn dropped(shared: &Shared, host: &Handle, id: &str, ended: Option<&str>) -> bool {
    let mut state = lock(shared);
    #[cfg(unix)]
    state.scheduler.disconnect(id);
    if state.detached {
        return false;
    }
    let why = "the chat disconnected before answering";
    // One ended to start again with tools has what waits sent to the next.
    let again = state.chat(id).is_some_and(Chat::restarts);
    state.settle_with_held(host, id, why, ended.is_some() && !again);
    let Some(chat) = state.chat_mut(id) else {
        return false;
    };
    let writer = chat.writer.take();
    repair::unsent(chat, None);
    let closing = chat.closing;
    if !closing {
        if let Some(why) = ended {
            chat.phase = Phase::Ended(why.to_owned());
            if !again {
                chat.drop_waiting();
            }
            state.unsaved |= chat.agent != crate::recording::AGENT;
            history::gone(&mut state, id);
            state.touch(id);
        } else if chat.phase != Phase::Reconnecting {
            chat.phase = Phase::Reconnecting;
            state.touch(id);
        }
    }
    drop(state);
    if let Some(writer) = writer {
        writer.close();
    }
    !closing && ended.is_none()
}

/// The protocol revision this client reads, which has pages of history: what
/// came after it (delta snapshots, lazy media) it never asks for, so a newer
/// program keeps sending it whole snapshots and changes.
const READS: u32 = 8;

fn closing(shared: &Shared, id: &str) -> bool {
    let state = lock(shared);
    state.detached || state.chat(id).is_none_or(|chat| chat.closing)
}

/// One connection, until it drops; true when the program said it exits.
pub(crate) fn session(
    shared: &Shared,
    host: &Handle,
    id: &str,
    (mut reader, mut writer): (impl Read, Line),
) -> bool {
    let (since, suggests) = {
        let state = lock(shared);
        let since = state
            .chat(id)
            .filter(|chat| !chat.needs_snapshot())
            .and_then(|chat| chat.cursor);
        (since, state.suggests)
    };
    let hello = ClientMessage::Hello {
        client: ClientKind::Gui,
        revision: READS,
        since,
        version: VERSION,
        auth: false,
        drafts: false,
        initial_tail: 0,
        lazy_media: false,
        reports: false,
        roles: false,
        viewed: false,
    };
    if write_frame(&mut writer, &hello).is_err() {
        return false;
    }
    {
        let mut state = lock(shared);
        // Dropped before the writer was stored: nothing else would shut
        // this connection.
        if state.detached {
            return false;
        }
        let waits = state
            .chat(id)
            .is_some_and(|chat| chat.pinned() || chat.restarts() || state.versions.waits(chat));
        writer.moltis_paused = state.moltis_paused(id);
        if let Some(chat) = state.chat_mut(id) {
            // What was sent while it started goes first, unless it waits for
            // its window too.
            let ready = if waits {
                Vec::new()
            } else {
                std::mem::take(&mut chat.held)
            };
            for (command_id, held) in ready {
                if !command(&mut writer, command_id, held, suggests) {
                    return false;
                }
            }
            chat.writer = Some(writer);
        }
    }
    loop {
        let Ok(Some(message)) = read_frame::<_, ServerMessage>(&mut reader) else {
            return false;
        };
        let told = history::Told::by(&message);
        let mut output = false;
        let mut state = lock(shared);
        let Some(chat) = state.chat_mut(id) else {
            return true;
        };
        match message {
            ServerMessage::Welcome { .. } => {
                // A valid cursor is resumed with changes, not a snapshot.
                if since.is_some() && chat.transcript.is_some() {
                    chat.reached();
                }
            },
            ServerMessage::Snapshot { cursor, transcript } => {
                chat.cursor = Some(cursor);
                chat.transcript = Some(*transcript);
                chat.output_revisions.on_snapshot();
                chat.reached();
                let summary = crate::poke::Summary::of(chat.transcript.as_ref());
                state.pokes.observe_snapshot(id, summary);
                if state.sharing.is_forwarded(id) {
                    let crate::State {
                        chats,
                        warm,
                        sharing,
                        ..
                    } = &mut *state;
                    if let Some(transcript) = chats
                        .iter()
                        .chain(warm.iter().map(|warm| &warm.chat))
                        .find(|chat| chat.id == id)
                        .and_then(|chat| chat.transcript.as_ref())
                    {
                        sharing.observe_forwarded_snapshot(id, transcript);
                    }
                }
                state.learn_commands(id, false);
                #[cfg(unix)]
                state.scheduler.disconnect(id);
            },
            ServerMessage::Change { ref change, cursor } => {
                let applied = chat
                    .transcript
                    .as_mut()
                    .map(|transcript| transcript.apply(change));
                match applied {
                    Some(Ok(())) => {
                        chat.cursor = Some(cursor);
                        chat.output_revisions.on_change(change);
                        let summary = crate::poke::Summary::of(chat.transcript.as_ref());
                        state.pokes.observe(id, summary);
                        // What is being typed in another client: no view
                        // here draws it.
                        if matches!(change, Change::Draft { .. }) {
                            continue;
                        }
                        output = matches!(
                            change,
                            Change::Push { .. }
                                | Change::Append { .. }
                                | Change::Replace { .. }
                                | Change::PermissionAsked { .. }
                                | Change::PermissionResolved { .. }
                                | Change::Turn { .. }
                                | Change::Status { .. }
                        );
                        if matches!(change, Change::Push { entry } if matches!(entry.kind, herdr_chat_protocol::EntryKind::User { .. }))
                            || matches!(change, Change::Queue { queued } if !queued.is_empty())
                        {
                            state.sharing.observe_prompt(id);
                        }
                        if state.sharing.is_forwarded(id) {
                            let crate::State {
                                chats,
                                warm,
                                sharing,
                                ..
                            } = &mut *state;
                            let transcript = chats
                                .iter()
                                .chain(warm.iter().map(|warm| &warm.chat))
                                .find(|chat| chat.id == id)
                                .and_then(|chat| chat.transcript.as_ref());
                            sharing.observe_forwarded_change(id, change, transcript);
                        }
                        if matches!(change, Change::Commands { .. }) {
                            state.learn_commands(id, true);
                        }
                        #[cfg(unix)]
                        state.scheduler.observe(id, &message);
                    },
                    // Out of step: start over from a snapshot.
                    Some(Err(_)) | None => {
                        chat.cursor = None;
                        return false;
                    },
                }
            },
            ServerMessage::Ack {
                id: command,
                ref rejected,
            } => {
                state
                    .sharing
                    .observe_forwarded_ack(id, command, rejected.is_some());
                #[cfg(unix)]
                state.scheduler.observe(id, &message);
                if rejected.is_some() {
                    state.pokes.rejected(id, command);
                }
                state.sharing.acknowledge(id, command, rejected.is_none());
                if rejected.is_some()
                    && let Some(chat) = state.chat_mut(id)
                {
                    repair::unsent(chat, Some(command));
                }
                if let std::collections::hash_map::Entry::Occupied(entry) =
                    state.pending.entry(command)
                    && entry.get().chat == id
                {
                    let pending = entry.remove();
                    if pending.action == "agent" {
                        state.finish_preference(command, rejected.is_none());
                    }
                    let answer = match rejected {
                        Some(why) => json!({
                            "reply": pending.reply, "action": pending.action,
                            "ok": false, "error": why.to_string(),
                        }),
                        None => json!({
                            "reply": pending.reply, "action": pending.action, "ok": true,
                        }),
                    };
                    send(host, &pending.to, &answer);
                }
            },
            ServerMessage::Bye { .. } => return true,
            ServerMessage::History {
                id: command,
                entries,
                has_more,
                trimmed,
            } => {
                if state
                    .pending
                    .get(&command)
                    .is_some_and(|pending| pending.chat == id && pending.action == "earlier")
                {
                    earlier::arrived(&mut state, host, command, &entries, has_more, trimmed);
                }
                continue;
            },
            // Answers to commands, or a revision, this client never asks for.
            ServerMessage::DeltaSnapshot(_)
            | ServerMessage::RailTabSource { .. }
            | ServerMessage::Media { .. }
            | ServerMessage::Outline { .. } => {},
        }
        // A live session can change agents without replacing its socket.
        // Re-evaluate before any automatic reply to that agent.
        if let Some(agent) = state
            .chat(id)
            .and_then(|chat| chat.transcript.as_ref())
            .and_then(|transcript| transcript.harnesses.as_ref())
            .and_then(|harnesses| harnesses.current)
            .map(Agent::wire_name)
            && state.chat(id).is_some_and(|chat| chat.agent != agent)
        {
            let available = state.moltis_available();
            if let Some(chat) = state.chat_mut(id) {
                // The conversation thread survives a handoff, the native
                // session belongs exclusively to the previous harness.
                chat.session = None;
                agent.clone_into(&mut chat.agent);
                let paused = !available && chat.local_moltis();
                if let Some(line) = &mut chat.writer {
                    line.moltis_paused = paused;
                }
                state.unsaved = true;
            }
        }
        if let Some(chat) = state.chat_mut(id)
            && chat.agent == "moltis"
            && let Some(thread) = chat.transcript.as_ref().and_then(|t| t.thread.as_ref())
            && chat.thread_id != Some(thread.id)
        {
            chat.thread_id = Some(thread.id);
            state.unsaved = true;
        }
        let builds = state.builds;
        let forwarded = state.sharing.is_forwarded(id);
        #[cfg(unix)]
        let automatic = !forwarded && !state.scheduler.suppresses_approvals(id);
        #[cfg(not(unix))]
        let automatic = !forwarded;
        if automatic
            && let Some(chat) = state.chat_mut(id)
            && !answer_own(chat, builds)
        {
            return false;
        }
        let mut ready = false;
        if let Some(chat) = state.chat_mut(id) {
            ready = chat.pinned()
                && chat.waiting() > 0
                && chat.startup_route() != crate::models::pin::Route::Starting;
            if let Some(session) = chat.transcript.as_ref().and_then(|t| t.session.as_ref())
                && chat.session.as_ref() != Some(&session.id)
            {
                chat.session = Some(session.id.clone());
                state.unsaved |= chat.agent != crate::recording::AGENT;
            }
        }
        history::heard(&mut state, id, told);
        state.touch(id);
        if (output && state.request_frame(id)) || ready {
            drop(state);
            host.wake();
        }
    }
}

// Recheck requests skipped during recovery without waiting for another
// server message. The agent may be waiting for this answer to continue.
#[cfg(unix)]
pub(crate) fn recover_permissions(
    state: &mut crate::State,
    guards: std::collections::HashSet<String>,
) {
    let warm = state.warm.iter_mut().map(|warm| &mut warm.chat);
    let pending: Vec<_> = state
        .chats
        .iter_mut()
        .chain(warm)
        .filter(|chat| {
            !state.detached
                && !chat.closing
                && chat.phase == Phase::Live
                && chat
                    .transcript
                    .as_ref()
                    .is_some_and(|t| !t.permissions.is_empty())
                && state.scheduler.suppresses_approvals(&chat.id)
        })
        .collect();
    state.scheduler.recover(guards);
    for chat in pending {
        if state.sharing.is_forwarded(&chat.id) || state.scheduler.suppresses_approvals(&chat.id) {
            continue;
        }
        if !answer_own(chat, state.builds)
            && let Some(line) = chat.writer.take()
        {
            line.close();
        }
    }
}

/// Answers what the chat's agent needs no user for (see `own`), once each:
/// all it asks in a mode that never asks, else the tools of plugins the user
/// trusts with that and, where it `builds`, what changes its window; false when the connection dropped.
fn answer_own(chat: &mut Chat, builds: bool) -> bool {
    let (Some(transcript), Some(writer)) = (&chat.transcript, &mut chat.writer) else {
        return true;
    };
    if writer.moltis_paused {
        return true;
    }
    writer
        .answered
        .retain(|id| transcript.permissions.iter().any(|asked| asked.id == *id));
    if transcript.permissions.len() == writer.answered.len() {
        return true;
    }
    let cwd = Path::new(&chat.cwd);
    let mut answers = own::freely(transcript);
    if chat.host.is_none() {
        answers.extend(own::plugins(transcript, &chat.given));
    }
    // One elsewhere has its edits looked at there first (`remote::edits`).
    if builds && chat.host.is_none() {
        answers.extend(own::answers(
            transcript,
            cwd,
            moonframe_providers::editable(),
        ));
    }
    for answer in answers {
        let Command::Answer { permission, .. } = &answer else {
            continue;
        };
        if writer.answered.contains(permission) {
            continue;
        }
        writer.answered.push(*permission);
        if !command(writer, CommandId::random(), answer, false) {
            return false;
        }
    }
    true
}

/// Sends `command` to the chat's program; false when it is not attached.
/// With `suggests`, a prompt asks the agent for the messages it suggests
/// sending next (`Origin::suggests`), which the app shows as buttons; an
/// older chat program ignores it.
pub(crate) fn command(
    writer: &mut Line,
    id: CommandId,
    mut command: Command,
    suggests: bool,
) -> bool {
    if writer.moltis_paused && !crate::models::availability::allowed_while_paused(&command) {
        return false;
    }
    if suggests
        && let Command::Prompt {
            origin: Some(origin),
            ..
        } = &mut command
    {
        origin.suggests = true;
    }
    write_frame(writer, &ClientMessage::Command { command, id }).is_ok()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
