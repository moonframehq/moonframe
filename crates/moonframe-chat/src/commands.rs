//! The herdr command each message a mod sends asks for.

use {
    crate::{Chat, Pending, Phase, State, auto, bang, hold, link, owner, poke},
    herdr_chat_protocol::{
        Agent, Attachment, Command, CommandId, Device, OptionValue, Origin, PermissionId, Via,
    },
    serde_json::{Value, json},
};

/// The longest prompt a mod may send.
const MAX_PROMPT: usize = 256 * 1024;
/// The longest context a mod may put before a prompt.
pub(crate) const MAX_CONTEXT: usize = 64 * 1024;

/// The actions a message may ask for, by the key that names each; the
/// first key a message carries is its action.
pub(crate) const ACTIONS: &[&str] = &[
    // Before `answer`, which one of its messages carries too.
    "tools",
    "tool_output",
    "earlier",
    "inspect_context",
    "compact_context",
    "open_subagent",
    "close_subagent",
    "start",
    "warm",
    "prompt",
    "cancel",
    "answer",
    "mode",
    "setting",
    "edit_queued",
    "unqueue",
    "send_now",
    "stop_activity",
    "agent",
    "prefer_agent",
    "auto_accept",
    "auto",
    "resume",
    "favorite",
    "keep_app",
    "drop_app",
    "interface",
    "keep_chat",
    "keep_only",
    "poke",
    "close",
    "export",
    "share_name",
    "live_link",
    "copy_live_link",
    "stop_sharing",
    "send_copy",
    "read_copy",
    "open_copy",
    "show_copy",
    "delete_copy",
    "show_example",
    "read_examples",
    "hide_examples",
    "history",
    "search",
    "open_past",
    "viewing",
    "read",
    "read_chat",
    "move",
    "about_chat",
    "rename_chat",
    "new_folder",
    "rename_folder",
    "delete_folder",
    "keep_chats",
    "look_host",
    "menu_bar",
    "new_chat_keys",
];

/// The chat a command message is for: `cancel` and `answer` name it in
/// their own key, the others in `chat`.
pub(crate) fn chat_of<'a>(action: &str, message: &'a Value) -> Option<&'a str> {
    let key = match action {
        "cancel" | "answer" => action,
        _ => "chat",
    };
    message.get(key).and_then(Value::as_str)
}

impl crate::Chats {
    pub(super) fn requested(
        &self,
        action: &str,
        id: &str,
        message: &Value,
        context: Option<&str>,
    ) -> Result<Command, String> {
        if action == "edit_queued" {
            return edit_queued(&crate::lock(&self.state), id, message);
        }
        // The fixture keys are the words submitted in the composer.
        let frame = context.filter(|_| {
            !crate::lock(&self.state)
                .chat(id)
                .is_some_and(|chat| chat.agent == crate::recording::AGENT)
        });
        command(action, message, frame)
    }
}

/// The herdr command a message asks for.
pub(crate) fn command(
    action: &str,
    message: &Value,
    context: Option<&str>,
) -> Result<Command, String> {
    let text = |key: &str| message.get(key).and_then(Value::as_str);
    Ok(match action {
        "prompt" => prompt(message, context)?,
        "cancel" => Command::Cancel,
        "answer" => answer(message)?,
        "mode" => Command::SetMode {
            id: text("mode").unwrap_or_default().to_owned(),
        },
        "setting" => Command::SetOption {
            id: text("setting").unwrap_or_default().to_owned(),
            value: match message.get("value") {
                Some(Value::Bool(value)) => OptionValue::Toggle { value: *value },
                Some(Value::String(id)) => OptionValue::Choice { id: id.clone() },
                _ => return Err("a setting's value is a choice's id or a boolean".to_owned()),
            },
        },
        "unqueue" => Command::Unqueue {
            id: queued(text("unqueue"))?,
        },
        "send_now" => Command::SendNow {
            id: queued(text("send_now"))?,
        },
        "stop_activity" => Command::StopActivity {
            call_id: text("stop_activity")
                .filter(|call| !call.is_empty())
                .ok_or("which activity?")?
                .to_owned(),
        },
        "agent" => {
            let name = moonframe_chat_view::agent_id(text("agent").unwrap_or_default());
            Command::SetAgent {
                agent: serde_json::from_value::<Agent>(json!(name))
                    .map_err(|_| format!("`{name}` is not an agent the chat knows"))?,
            }
        },
        "auto_accept" => Command::SetAutoAccept {
            on: message
                .get("auto_accept")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        },
        _ => return Err(format!("unknown action `{action}`")),
    })
}

/// A prompt, with the app's context framed before it and the files it
/// carries; typed in this app, on the machine the agent runs on.
fn prompt(message: &Value, context: Option<&str>) -> Result<Command, String> {
    let text = message
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let attachments: Vec<Attachment> = message
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|path| Attachment {
            path: path.to_owned(),
        })
        .collect();
    if text.trim().is_empty() && attachments.is_empty() {
        return Err("nothing to send".to_owned());
    }
    if text.len() > MAX_PROMPT {
        return Err(format!("a prompt is at most {MAX_PROMPT} bytes"));
    }
    let text = match context {
        Some(context) => moonframe_chat_view::frame(context, text),
        None => text.to_owned(),
    };
    Ok(typed(text, attachments))
}

/// `text` as a prompt typed in this app.
pub(crate) fn typed(text: String, attachments: Vec<Attachment>) -> Command {
    Command::Prompt {
        text,
        attachments,
        origin: Some(Origin::new(Device::Desktop, Via::Local)),
    }
}

/// An answer to a permission request: one of its options, or, to a
/// question, `answers`, the options' labels or the user's own words.
fn answer(message: &Value) -> Result<Command, String> {
    let permission = PermissionId(
        message
            .get("permission")
            .and_then(Value::as_u64)
            .ok_or("which permission?")?,
    );
    if let Some(answers) = message.get("answers") {
        let answers: Vec<String> = answers
            .as_array()
            .ok_or("`answers` is a list of texts")?
            .iter()
            .map(|answer| answer.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or("`answers` is a list of texts")?;
        return Ok(Command::AnswerQuestion {
            answers,
            permission,
        });
    }
    Ok(Command::Answer {
        option: message
            .get("option")
            .and_then(Value::as_str)
            .ok_or("which option?")?
            .to_owned(),
        permission,
    })
}

/// Replace just the visible words. The session also checks the token at
/// delivery, so a race with sending or another edit never starts a new turn.
pub(super) fn edit_queued(state: &State, chat: &str, message: &Value) -> Result<Command, String> {
    let id = queued(message["edit_queued"].as_str())?;
    let token = queued(message["token"].as_str())?;
    let text = message["replacement"].as_str().unwrap_or_default();
    if text.trim().is_empty() || text.trim_start().starts_with('/') || text.len() > MAX_PROMPT {
        return Err("Enter a message without a slash command.".into());
    }
    let row = state
        .chat(chat)
        .and_then(|c| c.transcript.as_ref())
        .and_then(|t| {
            t.queued.iter().find(|q| {
                q.id == id
                    && q.edit_token == Some(token)
                    && !q.steered
                    && q.guest.is_none()
                    && moonframe_chat_view::poke::poked(&q.text).0.is_none()
                    && moonframe_chat_view::auto::told(&q.text).0
                        != Some(moonframe_chat_view::auto::Sender::Auto)
            })
        })
        .ok_or("That prompt changed or left the queue.")?;
    let (_, old) = moonframe_chat_view::unframe(&row.text);
    let prefix = row.text.strip_suffix(old).unwrap_or_default();
    Ok(Command::EditQueued {
        id,
        edit_token: token,
        text: format!("{prefix}{text}"),
        keep: (0..row.attachments.len()).collect(),
        attachments: Vec::new(),
    })
}

/// A queued prompt's id, as the view gives it.
fn queued(id: Option<&str>) -> Result<CommandId, String> {
    serde_json::from_value(json!(id.unwrap_or_default()))
        .map_err(|_| "no such queued prompt".to_owned())
}

/// A message's `context`, at most [`MAX_CONTEXT`] bytes.
pub(crate) fn context_of(message: &Value) -> Result<Option<String>, String> {
    match message.get("context") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(context)) if context.len() > MAX_CONTEXT => {
            Err(format!("a context is at most {MAX_CONTEXT} bytes"))
        },
        Some(Value::String(context)) => Ok(Some(context.clone()).filter(|c| !c.trim().is_empty())),
        Some(_) => Err("a context is text".to_owned()),
    }
}

impl State {
    /// A draft may arrive before or after the worker's initial snapshot.
    /// In either order, recheck it on the provider tick before delivery.
    pub(super) fn submit(
        &mut self,
        host: &moonframe_providers::Handle,
        from: &str,
        id: &str,
        command: Command,
        reply: (Value, &'static str),
    ) -> Result<Option<Value>, String> {
        if matches!(command, Command::Cancel) && self.cancel_start(host, id, owner(from)) {
            return Ok(Some(json!({})));
        }
        let prompt = matches!(command, Command::Prompt { .. });
        let result = send(self, from, id, command, reply)?;
        if prompt && self.chat(id).is_some_and(Chat::pinned) {
            host.wake();
        }
        Ok(result)
    }
}

/// Sends `command` from `from` to chat `id`, or holds it while the chat is not
/// ready for it; answered when the program acknowledges it.
pub(crate) fn send(
    state: &mut State,
    from: &str,
    id: &str,
    command: Command,
    reply: (Value, &'static str),
) -> Result<Option<Value>, String> {
    queue(state, from, id, command, reply).map(|_| None)
}

/// Return the command ID so a caller can track the program's acknowledgement.
pub(super) fn queue(
    state: &mut State,
    from: &str,
    id: &str,
    command: Command,
    (reply, action): (Value, &'static str),
) -> Result<CommandId, String> {
    state.check_moltis_command(id, &command)?;
    let (command, answered) = auto::mark(state, id, command);
    let suggests = state.suggests;
    let waits = hold::waits(state, id, &command);
    let restarts = state.chat(id).is_some_and(Chat::restarts);
    let chat = state
        .chat_mut(id)
        .filter(|chat| chat.owner == owner(from))
        .ok_or_else(|| "no such chat".to_owned())?;
    crate::subagents::validate_stop(chat, &command, waits)?;
    let command_id = CommandId::random();
    let prompts = matches!(
        &command,
        Command::Prompt { text, .. } if !bang::is_slash_command(text)
    );
    let supersedes = matches!(command, Command::Cancel | Command::SendNow { .. })
        || matches!(command, Command::Prompt { .. }) && (!chat.fresh || !prompts);
    let poke_note = poke::classify(&command);
    let uploads = chat.uploads(&command);
    match chat.writer.as_mut() {
        Some(writer) if !uploads && !waits && chat.held.is_empty() => {
            if !link::command(writer, command_id, command, suggests) {
                return Err("the chat's program did not take it".to_owned());
            }
        },
        None if !restarts && !matches!(chat.phase, Phase::Starting | Phase::Reconnecting) => {
            return Err("the chat is not running".to_owned());
        },
        _ => {
            let kept = if uploads {
                chat.upload(command_id, command)
            } else {
                chat.hold(command_id, command)
            };
            if !kept {
                return Err("the chat is not ready yet".to_owned());
            }
        },
    }
    if supersedes {
        chat.validation = None;
    }
    // The start's context belongs to the first prompt sent, even one that
    // brought its own instead.
    if prompts {
        chat.context = None;
        let first_copy = chat.fresh && chat.past.branch_prefix.is_some();
        chat.fresh = false;
        state.unsaved |= first_copy;
    }
    state.autos.answered(id, answered);
    let summary = poke::Summary::of(state.chat(id).and_then(|chat| chat.transcript.as_ref()));
    state.pokes.note(id, command_id, poke_note, summary);
    state.pending.insert(command_id, Pending {
        chat: id.to_owned(),
        to: from.to_owned(),
        reply,
        action,
    });
    Ok(command_id)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
