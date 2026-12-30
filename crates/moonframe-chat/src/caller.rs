//! Who made a tool call, for the app's servers a chat's agents share: the
//! transcript names the sub-agent a call is a step of.

use {
    crate::{Shared, State, lock},
    herdr_chat_protocol::{EntryKind, ToolStatus},
    moonframe_providers::mcp::caller::{Caller, offer_callers},
    std::{path::Path, sync::Arc},
};

/// Calls in flight should be near the end. Bound work under the chat lock
/// even for a fabricated ID or a step omitted by the chat program.
const RECENT: usize = 128;
const MAX_ID_BYTES: usize = 256;

/// Answers for the chats in `state` as long as it is there.
pub(super) fn offer(state: &Shared) {
    let state = Arc::downgrade(state);
    offer_callers(move |window, call| {
        let state = state.upgrade()?;
        let state = state.try_lock().ok()?;
        of(&state, window, call)
    });
}

/// Tells `moonframe-env` the chats that run here, for the SSH key made for
/// agents: only what one of them started may use it.
pub(super) fn offer_running(state: &Shared) {
    let state = Arc::downgrade(state);
    moonframe_env::offer_chats(move || {
        let Some(state) = state.upgrade() else {
            return Vec::new();
        };
        running(&lock(&state))
    });
}

/// The chats whose program this app is connected to: a number kept from
/// before may be another program's now.
fn running(state: &State) -> Vec<moonframe_env::Chat> {
    let warm = state.warm.iter().map(|warm| &warm.chat);
    state
        .chats
        .iter()
        .chain(warm)
        .filter(|chat| chat.host.is_none() && chat.writer.is_some())
        .filter_map(|chat| {
            Some(moonframe_env::Chat {
                pid: chat.pid?,
                signing_birth: signing_birth(chat, state.is_warm(&chat.id)),
                agent: chat.agent.clone(),
                folder: chat.folder.clone(),
            })
        })
        .collect()
}

/// A writer alone is insufficient. Restored sessions have no launch
/// identity, and a prewarmed program has no active conversation yet.
fn signing_birth(chat: &crate::Chat, warm: bool) -> Option<u64> {
    if warm
        || chat.closing
        || chat.phase != crate::Phase::Live
        || !chat
            .given
            .iter()
            .any(|server| server == moonframe_env::SERVER)
    {
        return None;
    }
    chat.signing_birth
}

/// Who made `call` in the chat whose folder is `window`.
fn of(state: &State, window: &str, call: &str) -> Option<Caller> {
    if call.is_empty() || call.len() > MAX_ID_BYTES {
        return None;
    }
    let warm = state.warm.iter().map(|warm| &warm.chat);
    state
        .chats
        .iter()
        .chain(warm)
        .filter(|chat| {
            Path::new(&chat.cwd)
                .file_name()
                .is_some_and(|name| name == window)
        })
        .filter_map(|chat| chat.transcript.as_ref())
        .flat_map(|transcript| transcript.entries.iter().rev().take(RECENT))
        .find_map(|entry| match &entry.kind {
            EntryKind::Tool(tool) if tool.call_id == call => Some(tool),
            _ => None,
        })
        .and_then(|tool| {
            if !matches!(tool.status, ToolStatus::Pending | ToolStatus::InProgress) {
                return None;
            }
            match &tool.parent {
                None => Some(Caller::Chat),
                Some(id) if !id.is_empty() && id.len() <= MAX_ID_BYTES => {
                    Some(Caller::Helper(id.clone()))
                },
                Some(_) => None,
            }
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            auto::tests::provider,
            caller::{Caller, MAX_ID_BYTES, RECENT, of},
            lock,
        },
        herdr_chat_protocol::Transcript,
        serde_json::json,
    };

    #[test]
    fn only_a_fresh_listed_chat_given_the_server_can_request_signing() {
        let chats = provider();
        let mut state = lock(&chats.state);
        let chat = &mut state.chats[0];
        chat.phase = crate::Phase::Live;
        chat.given = vec![moonframe_env::SERVER.into()];
        chat.pid = Some(std::process::id());
        assert_eq!(super::signing_birth(chat, false), None);
        chat.signing_birth = Some(42);
        assert_eq!(super::signing_birth(chat, true), None);
        assert_eq!(super::signing_birth(chat, false), Some(42));
        chat.given.clear();
        assert_eq!(super::signing_birth(chat, false), None);
    }

    #[test]
    fn a_call_is_by_the_sub_agent_it_is_a_step_of() {
        let chats = provider();
        let mut state = lock(&chats.state);
        let tool = |id: usize, call: &str, parent: Option<&str>| {
            json!({ "id": id, "kind": { "type": "tool", "call_id": call, "title": "Change",
                "kind": "other", "parent": parent } })
        };
        let mut transcript = serde_json::to_value(Transcript::new("claude")).unwrap();
        let mut entries = vec![tool(0, "old", None)];
        entries.extend((1..RECENT).map(|id| tool(id, &format!("call-{id}"), None)));
        let mut ended = tool(RECENT, "ended", Some("task"));
        ended["kind"]["status"] = json!("completed");
        let mut step = tool(RECENT + 2, "step", Some("task"));
        step["kind"]["status"] = json!("in_progress");
        let oversized = "x".repeat(MAX_ID_BYTES + 1);
        entries.extend([
            ended,
            tool(RECENT + 1, "own", None),
            step,
            tool(RECENT + 3, "", None),
            tool(RECENT + 4, &oversized, None),
            tool(RECENT + 5, "bad-parent", Some(&oversized)),
            tool(RECENT + 6, "empty-parent", Some("")),
        ]);
        transcript["entries"] = json!(entries);
        state.chats[0].cwd = "/mods/window-3".to_owned();
        state.chats[0].transcript = Some(serde_json::from_value(transcript).unwrap());
        assert_eq!(of(&state, "window-3", "own"), Some(Caller::Chat));
        let helper = Caller::Helper("task".to_owned());
        assert_eq!(of(&state, "window-3", "step"), Some(helper));
        for call in [
            "other",
            "ended",
            "old",
            "",
            &oversized,
            "bad-parent",
            "empty-parent",
        ] {
            assert_eq!(of(&state, "window-3", call), None);
        }
        assert_eq!(of(&state, "window-4", "step"), None);
    }

    /// Its number may be another program's since, which would be let use the
    /// agents' SSH key.
    #[test]
    fn a_chat_the_app_is_not_connected_to_does_not_run() {
        let chats = provider();
        let mut state = lock(&chats.state);
        state.chats[0].pid = Some(std::process::id());
        state.chats[0].writer = None;
        assert!(super::running(&state).is_empty());
    }

    #[test]
    #[ignore = "timing for one miss under the chat lock"]
    fn caller_lookup_cost() {
        let chats = provider();
        let mut chat = crate::room::tests::busy(1, 10_000, crate::Phase::Live);
        chat.cwd = "/mods/window-3".to_owned();
        lock(&chats.state).chats[0] = chat;
        let start = std::time::Instant::now();
        for _ in 0..1_000 {
            let state = lock(&chats.state);
            assert_eq!(
                of(&state, "window-3", std::hint::black_box("missing")),
                None
            );
        }
        println!("60,000 entries, mean miss: {:?}", start.elapsed() / 1_000);
    }
}
