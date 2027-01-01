//! Refresh a session's own config options without transferring a setting or
//! reselecting a provider. Only a worker advertising this operation takes it.
use {
    super::Management,
    crate::{Phase, State, link},
    herdr_chat_protocol::{Command, CommandId, OptionKind, OptionValue, Status},
    moonframe_chat_view::{ChatView, Picker},
};

const REFRESH: &str = "refresh_models";

impl Management {
    pub(crate) fn refresh(&mut self, state: &mut State, changed: bool) {
        if changed {
            self.waiting = state
                .chats
                .iter()
                .filter(|chat| {
                    chat.agent == "moltis" && chat.host.is_none() && chat.phase == Phase::Live
                })
                .map(|chat| chat.id.clone())
                .collect();
        }
        // Busy chats get one refresh on their next idle update. No timer,
        // no command queued across a disconnect, no approval or prompt.
        self.waiting.retain(|id| {
            let Some(chat) = state.chat_mut(id) else {
                return false;
            };
            if chat.agent != "moltis" || chat.host.is_some() || chat.phase != Phase::Live {
                return false;
            }
            let Some(t) = &chat.transcript else {
                return false;
            };
            if !t
                .options
                .iter()
                .any(|o| o.id == REFRESH && matches!(o.kind, OptionKind::Toggle { current: false }))
            {
                return false;
            }
            if t.status == Status::Working || !t.permissions.is_empty() || !chat.held.is_empty() {
                return true;
            }
            if t.status == Status::Idle
                && let Some(writer) = &mut chat.writer
            {
                let command = Command::SetOption {
                    id: REFRESH.into(),
                    value: OptionValue::Toggle { value: true },
                };
                link::command(writer, CommandId::random(), command, false);
            }
            false
        });
    }
}

/// Only a refresh-capable worker defines an absent/empty picker as
/// requiring a selection. Older helpers may omit their controls entirely.
pub(crate) fn session(view: &mut ChatView) -> bool {
    let count = view.settings.len();
    view.settings.retain(|o| o.id != REFRESH);
    label(view.model.as_mut());
    count != view.settings.len() && view.model.as_ref().is_none_or(|m| m.current.is_empty())
}

pub(crate) fn label(model: Option<&mut Picker>) {
    let Some(model) = model else {
        return;
    };
    if model.current.is_empty() {
        model.current_name = "Choose a model".into();
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::{auto, lock, project},
        herdr_chat_protocol::{ClientMessage, read_frame},
        moonframe_chat_view::Limits,
        serde_json::json,
    };

    #[test]
    fn refresh_waits_for_idle_and_never_adopts_a_new_default() {
        let dir = tempfile::tempdir().unwrap();
        let (mut chats, _, mut peer) = auto::tests::windowed(dir.path());
        let mut state = lock(&chats.state);
        let chat = &mut state.chats[0];
        chat.agent = "moltis".into();
        let t = chat.transcript.as_mut().unwrap();
        t.status = Status::Working;
        t.options = serde_json::from_value(json!([
            {"id":"model","name":"Model","category":"model","kind":{"type":"select","current":"","choices":[{"id":"new","name":"Same"}]}},
            {"id":REFRESH,"name":"Refresh","category":"other","kind":{"type":"toggle","current":false}}
        ])).unwrap();
        let view = &project::shown(chat, &Limits::FULL, None, 123)[0].1;
        assert_eq!(view["model"]["current_name"], "Choose a model");
        assert!(!view.to_string().contains(REFRESH));
        chats.models.refresh(&mut state, true);
        assert_eq!(chats.models.waiting, ["c1"]);
        state.chats[0].transcript.as_mut().unwrap().status = Status::Idle;
        chats.models.refresh(&mut state, false);
        assert!(chats.models.waiting.is_empty());
        let Some(ClientMessage::Command {
            command: Command::SetOption { id, value },
            ..
        }) = read_frame(&mut peer).unwrap()
        else {
            panic!()
        };
        assert_eq!(id, REFRESH);
        assert_eq!(value, OptionValue::Toggle { value: true });
        let t = state.chats[0].transcript.as_mut().unwrap();
        t.options.pop();
        t.status = Status::Working;
        chats.models.refresh(&mut state, true);
        assert!(chats.models.waiting.is_empty());
    }
}
