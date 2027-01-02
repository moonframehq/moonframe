//! A private reply on demand. ACP gives us usage and a transcript, not the
//! model request. Never apportion the reported total across transcript rows.

use {
    crate::{Chat, Phase, State, commands, hold, lock, owner},
    herdr_chat_protocol::{EntryKind, Status, ToolContent, Transcript},
    serde_json::{Value, json},
    std::sync::Mutex,
};

pub(super) fn handle(
    shared: &Mutex<State>,
    from: &str,
    action: &'static str,
    message: &Value,
) -> Result<Option<Value>, String> {
    let id = message["chat"].as_str().ok_or("which chat?")?;
    let mut state = lock(shared);
    let chat = state
        .chat(id)
        .filter(|c| c.owner == owner(from))
        .ok_or("no such chat")?;
    // Prefer what ACP actually sent. A saved display copy can lack tool
    // results, notes and the frames surrounding the user's words.
    let live = chat.transcript.as_ref();
    let transcript = live
        .or_else(|| chat.told())
        .ok_or("The chat is still loading.")?;
    let offered = chat.phase == Phase::Live
        && !chat.closing
        && live.is_some()
        && !transcript.read_only
        && transcript
            .commands
            .iter()
            .any(|cmd| matches!(cmd.name.as_str(), "compact" | "/compact"));
    if action == "inspect_context" {
        return Ok(Some(json!({
            "chat": id,
            "estimates": estimates(transcript),
            "partial": transcript.truncated || live.is_none(),
            "compact": offered,
        })));
    }
    if !offered {
        return Err("This session does not offer /compact.".into());
    }
    // A turn or agent switch can race a click. Check the live session
    // again under the same lock as dispatch and never enqueue behind it.
    let command = commands::typed("/compact".into(), Vec::new());
    if !idle(chat, transcript)
        || hold::waits(&state, id, &command)
        || state
            .pending
            .values()
            .any(|p| p.chat == id && matches!(p.action, "prompt" | "agent" | "compact_context"))
    {
        return Err("Wait for the chat to be idle before compacting.".into());
    }
    commands::send(
        &mut state,
        from,
        id,
        command,
        (message["id"].clone(), action),
    )
}

fn idle(chat: &Chat, transcript: &Transcript) -> bool {
    chat.writer.is_some()
        && chat.waiting() == 0
        && transcript.status == Status::Idle
        && transcript.turn.is_none()
        && transcript.queued.is_empty()
        && transcript.permissions.is_empty()
}

/// Roughly four UTF-8 bytes per token, rounded once per category. Keep this
/// bounded even for large histories, without cloning entries or reading files.
fn estimates(transcript: &Transcript) -> Value {
    const MAX_ENTRIES: usize = 4096;
    let mut instructions = 0;
    let mut notes = 0;
    let mut prompts = 0;
    let mut replies = 0;
    let mut reasoning = 0;
    let mut calls = 0;
    let mut titles = 0;
    let mut results = 0;
    let mut changes = 0;
    let mut images = 0;
    let mut files = 0_usize;
    for entry in transcript.entries.iter().rev().take(MAX_ENTRIES) {
        match &entry.kind {
            EntryKind::User {
                text,
                note,
                files: count,
                ..
            } => {
                let (frame, prompt) = moonframe_chat_view::unframe(text);
                instructions += frame.map_or(0, str::len);
                notes += note.as_ref().map_or(0, String::len);
                prompts += prompt.len();
                files = files.saturating_add(*count);
            },
            EntryKind::Agent { text } => replies += text.len(),
            EntryKind::Thought { text } => reasoning += text.len(),
            EntryKind::Tool(tool) => {
                calls += 1;
                titles += tool.title.len();
                for part in &tool.content {
                    match part {
                        ToolContent::Text { text } => results += text.len(),
                        ToolContent::Diff { old, new, .. } => {
                            changes += old.as_ref().map_or(0, String::len) + new.len();
                        },
                        ToolContent::Image { .. } => images += 1,
                        ToolContent::Terminal { .. } => {},
                    }
                }
            },
            EntryKind::Image { .. } => images += 1,
            EntryKind::Turn(_) | EntryKind::Notice { .. } | EntryKind::Handoff(_) => {},
        }
    }
    json!({
        "instructions": instructions.div_ceil(4),
        "notes": notes.div_ceil(4),
        "prompts": prompts.div_ceil(4),
        "replies": replies.div_ceil(4),
        "reasoning": reasoning.div_ceil(4),
        "titles": titles.div_ceil(4),
        "results": results.div_ceil(4),
        "changes": changes.div_ceil(4),
        "calls": calls,
        "files": files,
        "images": images,
        "limited": transcript.entries.len() > MAX_ENTRIES,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
