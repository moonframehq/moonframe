//! Who made a tool call, for the app's servers a chat's agents share: the
//! transcript names the sub-agent a call is a step of.

use {
    super::{Shared, State, lock},
    herdr_chat_protocol::EntryKind,
    moonframe_providers::mcp::caller::{Caller, offer_callers},
    std::{path::Path, sync::Arc},
};

/// Answers for the chats in `state` as long as it is there.
pub(super) fn offer(state: &Shared) {
    let state = Arc::downgrade(state);
    offer_callers(move |window, call| {
        let state = state.upgrade()?;
        let state = lock(&state);
        of(&state, window, call)
    });
}

/// Who made `call` in the chat whose folder is `window`.
fn of(state: &State, window: &str, call: &str) -> Option<Caller> {
    let warm = state.warm.iter().map(|warm| &warm.chat);
    state
        .chats
        .iter()
        .chain(warm)
        .filter(|chat| Path::new(&chat.cwd).file_name().is_some_and(|name| name == window))
        .filter_map(|chat| chat.transcript.as_ref())
        // It is being made now, so it is near the end.
        .flat_map(|transcript| transcript.entries.iter().rev())
        .find_map(|entry| match &entry.kind {
            EntryKind::Tool(tool) if tool.call_id == call => Some(
                tool.parent
                    .clone()
                    .map_or(Caller::Chat, Caller::Helper),
            ),
            _ => None,
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*, crate::auto::tests::provider, herdr_chat_protocol::Transcript, serde_json::json,
    };

    #[test]
    fn a_call_is_by_the_sub_agent_it_is_a_step_of() {
        let chats = provider();
        let mut state = lock(&chats.state);
        let tool = |id: u64, call: &str, parent: Option<&str>| {
            json!({ "id": id, "kind": { "type": "tool", "call_id": call, "title": "Change",
                "kind": "other", "parent": parent } })
        };
        let mut transcript = serde_json::to_value(Transcript::new("claude")).unwrap();
        transcript["entries"] = json!([tool(1, "own", None), tool(2, "step", Some("task"))]);
        state.chats[0].cwd = "/mods/window-3".to_owned();
        state.chats[0].transcript = Some(serde_json::from_value(transcript).unwrap());
        assert_eq!(of(&state, "window-3", "own"), Some(Caller::Chat));
        let helper = Caller::Helper("task".to_owned());
        assert_eq!(of(&state, "window-3", "step"), Some(helper));
        assert_eq!(of(&state, "window-3", "other"), None);
        assert_eq!(of(&state, "window-4", "step"), None);
    }
}
