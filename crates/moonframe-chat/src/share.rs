//! One live link per chat provider. Only the shell may receive its bearer link.

use {
    crate::{Chat, Phase, Shared, lock, send_to},
    moonframe_providers::{Handle, to_json},
    moonframe_share::{Event, Live, Relay, Source},
    serde_json::{Value, json},
    std::sync::Arc,
};

#[derive(Default)]
pub(crate) struct Sharing {
    active: Option<(String, Live)>,
}

impl Sharing {
    pub(crate) fn changed(&self, id: &str) {
        if let Some((chat, live)) = &self.active
            && chat == id
        {
            live.changed();
        }
    }

    pub(crate) fn stop(&mut self, id: &str) -> bool {
        self.active.take_if(|(chat, _)| chat == id).is_some()
    }
}

fn available(chat: &Chat) -> bool {
    chat.owner == "shell"
        && !chat.closing
        && chat.host.is_none()
        && chat.phase == Phase::Live
        && chat.writer.is_some()
}

pub(crate) fn handle(
    shared: &Shared,
    host: &Handle,
    from: &str,
    action: &'static str,
    message: &Value,
) -> Result<Option<Value>, String> {
    if from != "shell" {
        return Err("Only the shell may share a chat".into());
    }
    let id = message[action].as_str().ok_or("Choose a chat")?;
    let mut state = lock(shared);
    if action == "stop_sharing" {
        if !state.sharing.stop(id) {
            return Err("This chat is not shared".into());
        }
        return Ok(Some(json!({ "chat": id })));
    }
    let source = state
        .chat(id)
        .filter(|chat| !state.is_warm(id) && !state.detached && available(chat))
        .and_then(|chat| {
            Source::capture(
                chat.endpoint.as_ref()?,
                chat.cursor?,
                chat.transcript.as_ref()?,
            )
        })
        .ok_or("Choose a connected local chat")?;
    if state
        .sharing
        .active
        .as_ref()
        .is_some_and(|(_, live)| !live.ended())
    {
        return Err("Stop the current live link first".into());
    }

    // Trust only provider settings, never an endpoint from a message.
    let settings = to_json(host.settings());
    let relay = &settings["share_relay"];
    let relay = relay["address"]
        .as_str()
        .zip(relay["pin"].as_str())
        .and_then(|(address, pin)| Relay::pinned(address, pin))
        .ok_or("Configure a sharing relay and its certificate pin first")?;
    let weak = Arc::downgrade(shared);
    let chat_id = id.to_owned();
    let read = move || {
        let shared = weak.upgrade()?;
        let state = lock(&shared);
        let chat = state
            .chat(&chat_id)
            .filter(|chat| !state.detached && available(chat))?;
        source.snapshot(
            chat.endpoint.as_ref()?,
            chat.cursor?,
            chat.transcript.as_ref()?,
        )
    };
    let origin = host.origin();
    let host = host.clone();
    let reply = message.get("id").cloned().unwrap_or_else(|| json!(action));
    let chat = id.to_owned();
    let live = Live::start(relay, read, move |event| {
        let mut answer = match event {
            Event::Ready { link, expires_ms } => {
                json!({ "ok": true, "link": link, "expires_ms": expires_ms })
            },
            Event::Ended(Ok(())) => json!({ "ok": true, "ended": true }),
            Event::Ended(Err(error)) => {
                json!({ "ok": false, "ended": true, "error": error.to_string() })
            },
        };
        answer["action"] = json!(action);
        answer["chat"] = json!(chat);
        answer["reply"] = reply.clone();
        send_to(&host, origin, "shell", &answer);
    })
    .map_err(|error| error.to_string())?;
    state.sharing.active = Some((id.to_owned(), live));
    Ok(None)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{auto::tests::provider, connection, lock, tests::host},
        herdr_chat_protocol::{Cursor, EndpointId, SessionInfo},
        serde_json::json,
    };

    #[test]
    fn live_links_require_the_shell_a_connected_chat_and_a_host_pin() {
        let mut chats = provider();
        let dir = tempfile::tempdir().unwrap();
        let (host, _) = host("{}", dir.path());
        let ask = json!({"live_link": "c1", "share_relay": {"address": "https://127.0.0.1:1", "pin": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}});
        for from in ["window-1", "shell/component#1"] {
            assert!(chats.handle(&host, from, &ask).unwrap().1.is_err());
        }
        assert_eq!(
            chats.handle(&host, "shell", &ask).unwrap().1.unwrap_err(),
            "Choose a connected local chat"
        );
        let ((_, writer), _peer) = connection::pair();
        {
            let mut state = lock(&chats.state);
            let chat = &mut state.chats[0];
            chat.writer = Some(writer);
            chat.cursor = Some(Cursor::new_epoch());
            chat.endpoint = Some(EndpointId::random());
            chat.transcript.as_mut().unwrap().session = Some(SessionInfo {
                restored_entries: Default::default(),
                can_steer: false,
                id: "local".into(),
                cwd: None,
                title: None,
                continued: None,
            });
        }
        assert_eq!(
            chats.handle(&host, "shell", &ask).unwrap().1.unwrap_err(),
            "Configure a sharing relay and its certificate pin first"
        );
        assert!(
            chats
                .handle(&host, "shell", &json!({"stop_sharing":"c1"}))
                .unwrap()
                .1
                .is_err()
        );
    }
}
