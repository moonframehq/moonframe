//! One live link per provider. The guarded share panel asks the native
//! host to copy the invitation, so no Luau state ever contains the URL.

mod name;

use {
    crate::{Chat, Chats, Phase, lock, send_to},
    moonframe_providers::{Handle, to_json},
    moonframe_share::{Event, Live, Relay, Source},
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::sync::Arc,
};

struct Active {
    chat: String,
    ticket: Arc<()>,
    live: Live,
    invitation: Option<(SecretString, u64)>,
}

#[derive(Default)]
pub(crate) struct Sharing {
    active: Option<Active>,
}

impl Sharing {
    pub(crate) fn status(&self) -> Value {
        let Some(active) = &self.active else {
            return Value::Null;
        };
        json!({ "chat": active.chat, "expires_ms": active.invitation.as_ref().map(|(_, expiry)| expiry) })
    }

    pub(crate) fn changed(&self, id: &str) {
        if let Some(active) = &self.active
            && active.chat == id
        {
            active.live.changed();
        }
    }

    pub(crate) fn stop(&mut self, id: &str) -> bool {
        self.active.take_if(|active| active.chat == id).is_some()
    }
}

fn available(chat: &Chat) -> bool {
    chat.owner == "shell"
        && !chat.closing
        && chat.host.is_none()
        && chat.phase == Phase::Live
        && chat.writer.is_some()
}

fn relays(settings: &Value) -> Result<Vec<Relay>, String> {
    let Some(relay) = settings.get("share_relay") else {
        return Ok(Relay::public());
    };
    relay["address"]
        .as_str()
        .zip(relay["pin"].as_str())
        .and_then(|(address, pin)| Relay::pinned(address, pin))
        .map(|relay| vec![relay])
        .ok_or_else(|| "Check the sharing relay address and certificate pin".into())
}

impl Chats {
    /// Use the desktop's short-lived clipboard for invitations.
    pub fn with_link_copy(copy: fn(String)) -> Self {
        let mut chats = Self::default();
        chats.copy_link = Some(copy);
        chats
    }

    pub(crate) fn share(
        &self,
        host: &Handle,
        from: &str,
        action: &'static str,
        message: &Value,
    ) -> Result<Option<Value>, String> {
        let panel = from
            .strip_prefix("shell/chat-share#share-")
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()));
        if from != "shell" && !panel {
            return Err("Only the shell may share a chat".into());
        }
        // This is a private reply to the guarded panel in the originating
        // window. A local account name is never part of app.chat.
        if action == "share_name" {
            if !panel {
                return Err("Only the share panel may ask for a sender name".into());
            }
            return Ok(Some(json!({ "name": name::suggestion() })));
        }
        let id = message[action].as_str().ok_or("Choose a chat")?;
        let mut state = lock(&self.state);
        if action == "stop_sharing" {
            if !state.sharing.stop(id) {
                return Err("This chat is not shared".into());
            }
            state.dirty = true;
            return Ok(Some(json!({ "chat": id })));
        }
        let copy = self
            .copy_link
            .ok_or("Live links need the desktop clipboard")?;
        if action == "copy_live_link" {
            let (link, expiry) = state
                .sharing
                .active
                .as_ref()
                .filter(|active| active.chat == id)
                .and_then(|active| active.invitation.as_ref())
                .filter(|(_, expires)| *expires > crate::now_ms())
                .ok_or("The live link is no longer available")?;
            copy(link.expose_secret().to_owned());
            return Ok(Some(json!({ "chat": id, "expires_ms": expiry })));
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
        if state.sharing.active.is_some() {
            return Err("Stop the current live link first".into());
        }

        let relays = relays(&to_json(host.settings()))?;
        let weak = Arc::downgrade(&self.state);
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
        let to = from.to_owned();
        let chat = id.to_owned();
        let weak = Arc::downgrade(&self.state);
        // The same chat may already have another link when a worker exits.
        let ticket = Arc::new(());
        let current = ticket.clone();
        let live = Live::start(relays, read, move |event| {
            let Some(shared) = weak.upgrade() else {
                return;
            };
            let mut state = lock(&shared);
            let Some(active) = state
                .sharing
                .active
                .as_mut()
                .filter(|active| Arc::ptr_eq(&active.ticket, &current))
            else {
                return;
            };
            let error = match event {
                Event::Ready { link, expires_ms } => {
                    active.invitation = Some((link.into(), expires_ms));
                    None
                },
                Event::Ended(result) => {
                    state.sharing.active = None;
                    result.err()
                },
            };
            state.dirty = true;
            drop(state);
            host.wake();
            if let Some(error) = error {
                send_to(
                    &host,
                    origin,
                    &to,
                    &json!({
                        "action": action, "chat": chat, "ok": false, "error": error.to_string()
                    }),
                );
            }
        })
        .map_err(|error| error.to_string())?;
        state.sharing.active = Some(Active {
            chat: id.to_owned(),
            ticket,
            live,
            invitation: None,
        });
        state.dirty = true;
        Ok(None)
    }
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
    fn only_the_guarded_share_panel_can_request_the_account_name() {
        let mut chats = provider();
        let dir = tempfile::tempdir().unwrap();
        let (host, _) = host("{}", dir.path());
        let ask = json!({"share_name": true});
        for from in [
            "shell",
            "window-1",
            "shell/chat-share#share-1/child",
            "shell#2/chat-share#share-1",
        ] {
            assert!(chats.handle(&host, from, &ask).unwrap().1.is_err());
        }
        let reply = chats
            .handle(&host, "shell/chat-share#share-1", &ask)
            .unwrap()
            .1
            .unwrap()
            .unwrap();
        assert!(reply.get("name").is_some());
    }

    #[test]
    fn an_explicit_relay_never_falls_back_to_public_ones() {
        use crate::share::relays;
        assert!(relays(&json!({})).unwrap().len() >= 2);
        assert!(relays(&json!({"share_relay": null})).is_err());
        let host = json!({"share_relay": {"address": "https://example.org", "pin": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}});
        assert_eq!(relays(&host).unwrap().len(), 1);
    }

    #[test]
    fn live_links_require_the_guarded_panel_a_connected_chat_and_valid_settings() {
        let mut chats = provider();
        chats.copy_link = Some(drop);
        let dir = tempfile::tempdir().unwrap();
        let (host, _) = host(r#"{"share_relay":{}}"#, dir.path());
        let ask = json!({"live_link": "c1", "share_relay": {"address": "https://127.0.0.1:1", "pin": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}});
        for from in [
            "window-1",
            "shell/component#1",
            "shell/chat-share#share-1/child",
            "shell#2/chat-share#share-1",
        ] {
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
            chats
                .handle(&host, "shell/chat-share#share-1", &ask)
                .unwrap()
                .1
                .unwrap_err(),
            "Check the sharing relay address and certificate pin"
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
