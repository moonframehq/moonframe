//! One live link per provider. The guarded share panel asks the native
//! host to copy the invitation, so no Luau state ever contains the URL.

mod name;
pub(crate) mod note;

use {
    crate::{Chat, Chats, Phase, State, link, lock, send_to},
    herdr_chat_protocol::{Command, CommandId},
    moonframe_providers::{Handle, to_json},
    moonframe_share::{Event, Live, Relay, Source},
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::sync::Arc,
};

pub(crate) type CopyLink = fn(String, Box<dyn FnOnce(bool) + Send>);

struct Active {
    chat: String,
    ticket: CommandId,
    live: Live,
    invitation: Option<(SecretString, u64)>,
}

#[derive(Default)]
pub(crate) struct Sharing {
    active: Option<Active>,
    forwarded: std::collections::HashMap<String, note::Forwarded>,
}

impl Sharing {
    pub(crate) fn is_forwarded(&self, id: &str) -> bool {
        self.forwarded.contains_key(id)
    }

    pub(crate) fn start_forwarded(&mut self, id: String, cmd: CommandId, text: String) {
        self.forwarded
            .insert(id, note::Forwarded::queued(cmd, text));
    }

    pub(crate) fn observe_forwarded_snapshot(
        &mut self,
        id: &str,
        transcript: &herdr_chat_protocol::Transcript,
    ) {
        if let Some(guard) = self.forwarded.get_mut(id)
            && !guard.keep_snapshot(transcript)
        {
            self.forwarded.remove(id);
        }
    }

    pub(crate) fn observe_forwarded_change(
        &mut self,
        id: &str,
        change: &herdr_chat_protocol::Change,
        transcript: Option<&herdr_chat_protocol::Transcript>,
    ) {
        if let Some(guard) = self.forwarded.get_mut(id)
            && !guard.keep_change(change, transcript)
        {
            self.forwarded.remove(id);
        }
    }

    pub(crate) fn observe_forwarded_ack(&mut self, id: &str, cmd: CommandId, rejected: bool) {
        if let Some(guard) = self.forwarded.get(id)
            && !guard.keep_ack(cmd, rejected)
        {
            self.forwarded.remove(id);
        }
    }

    pub(crate) fn status(&self) -> Value {
        let Some(active) = &self.active else {
            return Value::Null;
        };
        json!({ "chat": active.chat, "generation": active.ticket, "expires_ms": active.invitation.as_ref().map(|(_, expiry)| expiry) })
    }

    pub(crate) fn changed(&self, id: &str) {
        if let Some(active) = &self.active
            && active.chat == id
        {
            active.live.changed();
        }
    }

    pub(crate) fn acknowledge(&mut self, id: &str, command: CommandId, accepted: bool) {
        if let Some(active) = &mut self.active
            && active.chat == id
            && active.ticket == command
        {
            active.live.acknowledge(accepted);
        }
    }

    // The agent removes a queued prompt before publishing its user entry.
    // If the click fell between those events, the entry precedes SetShared's
    // ordered ACK. Refuse setup only while that ACK is still outstanding.
    pub(crate) fn observe_prompt(&mut self, id: &str) {
        if let Some(active) = &mut self.active
            && active.chat == id
        {
            active.live.interrupt();
        }
    }

    fn current(&self, id: &str, message: &Value) -> Option<&Active> {
        self.active
            .as_ref()
            .filter(|active| active.chat == id && message["generation"] == json!(active.ticket))
    }
}

impl State {
    /// Only gate creation. New prompts may queue normally once sharing starts.
    pub(crate) fn can_start_share(&self, chat: &Chat) -> bool {
        self.is_shareable(chat) && !self.has_waiting_prompts(chat)
    }

    /// Whether a link could be made, were no prompt still on its way.
    pub(crate) fn is_shareable(&self, chat: &Chat) -> bool {
        !self.detached && !self.is_warm(&chat.id) && available(chat)
    }

    fn has_waiting_prompts(&self, chat: &Chat) -> bool {
        chat.waiting() > 0
            || chat
                .transcript
                .as_ref()
                .is_some_and(|t| !t.queued.is_empty())
            || self
                .pending
                .values()
                .any(|p| p.chat == chat.id && matches!(p.action, "prompt" | "send_now"))
    }

    pub(crate) fn stop_sharing(&mut self, id: &str) {
        if self
            .sharing
            .active
            .as_ref()
            .is_some_and(|active| active.chat == id)
        {
            self.stop_active_share();
        }
    }

    pub(crate) fn stop_active_share(&mut self) {
        let Some(active) = self.sharing.active.take() else {
            return;
        };
        drop(active.live);
        // The chat program also clears notices on disconnect. Use the
        // original ID so a delayed stop cannot affect another share.
        if let Some(writer) = self
            .chat_mut(&active.chat)
            .and_then(|chat| chat.writer.as_mut())
        {
            let off = Command::SetShared {
                share: active.ticket.0,
                on: false,
                tools: false,
            };
            link::command(writer, CommandId::random(), off, false);
        }
        self.dirty = true;
    }
}

pub(crate) fn available(chat: &Chat) -> bool {
    chat.owner == "shell"
        && !chat.closing
        && chat.host.is_none()
        && chat.phase == Phase::Live
        && chat.writer.is_some()
        && chat.endpoint.is_some()
        && chat.cursor.is_some()
        && chat.transcript.as_ref().and_then(Source::session).is_some()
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
    pub fn with_link_copy(copy: CopyLink) -> Self {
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
            state
                .sharing
                .current(id, message)
                .ok_or("The live link has changed")?;
            state.stop_active_share();
            return Ok(Some(json!({ "chat": id })));
        }
        let copy = self
            .copy_link
            .ok_or("Live links need the desktop clipboard")?;
        if action == "copy_live_link" {
            let active = state
                .sharing
                .current(id, message)
                .ok_or("The live link has changed")?;
            let (link, _) = active
                .invitation
                .as_ref()
                .filter(|(_, expires)| *expires > crate::now_ms())
                .ok_or("The live link is no longer available")?;
            let link = link.expose_secret().to_owned();
            let ticket = active.ticket;
            drop(state);
            let origin = host.origin();
            let host = host.clone();
            let chat = id.to_owned();
            let to = from.to_owned();
            copy(
                link,
                Box::new(move |ok| {
                    let mut answer =
                        json!({ "action": action, "chat": chat, "generation": ticket, "ok": ok });
                    if !ok {
                        answer["error"] = json!("Could not copy the link to the clipboard");
                    }
                    send_to(&host, origin, &to, &answer);
                }),
            );
            return Ok(None);
        }
        let source = state
            .chat(id)
            .filter(|chat| state.can_start_share(chat))
            .and_then(|chat| {
                Source::capture(
                    chat.endpoint.as_ref()?,
                    chat.cursor?,
                    chat.transcript.as_ref()?,
                )
            })
            .ok_or("Choose a connected local chat with no waiting prompts")?;
        if state.sharing.active.is_some() {
            return Err("Stop the current live link first".into());
        }

        let relays = relays(&to_json(host.settings()))?;
        let ticket = CommandId::random();
        let weak = Arc::downgrade(&self.state);
        let chat_id = id.to_owned();
        let read = move || {
            let shared = weak.upgrade()?;
            let state = lock(&shared);
            if state.sharing.active.as_ref()?.ticket != ticket {
                return None;
            }
            let chat = state
                .chat(&chat_id)
                .filter(|chat| !state.detached && available(chat))?;
            let pending = source.collect(
                chat.endpoint.as_ref()?,
                chat.cursor?,
                chat.transcript.as_ref()?,
            )?;
            drop(state);
            Some(pending.finish())
        };
        let origin = host.origin();
        let host = host.clone();
        let to = from.to_owned();
        let chat = id.to_owned();
        let weak = Arc::downgrade(&self.state);
        // The same chat may already have another link when a worker exits.
        let live = Live::start(relays, read, move |event| {
            let Some(shared) = weak.upgrade() else {
                return;
            };
            let mut state = lock(&shared);
            let Some(active) = state
                .sharing
                .active
                .as_mut()
                .filter(|active| active.ticket == ticket)
            else {
                return;
            };
            let error = match event {
                Event::Ready { link, expires_ms } => {
                    active.invitation = Some((link.into(), expires_ms));
                    None
                },
                Event::Ended(result) => {
                    state.stop_active_share();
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
        let notice = Command::SetShared {
            share: ticket.0,
            on: true,
            tools: false,
        };
        let writer = state
            .chat_mut(id)
            .and_then(|chat| chat.writer.as_mut())
            .ok_or("Choose a connected local chat")?;
        if !link::command(writer, ticket, notice, false) {
            return Err("Could not notify the chat program about sharing".into());
        }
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
        herdr_chat_protocol::{
            ClientMessage, Command, CommandId, Cursor, EndpointId, SessionInfo, read_frame,
        },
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
        chats.copy_link = Some(|_, _| panic!("unexpected clipboard write"));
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
            "Choose a connected local chat with no waiting prompts"
        );
        let _peer = connect(&chats);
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

    fn connect(chats: &crate::Chats) -> sheprd_client::private_endpoint::Reader {
        let ((_, writer), (mut peer, _)) = connection::pair();
        {
            let mut state = lock(&chats.state);
            let chat = &mut state.chats[0];
            chat.writer = Some(writer);
            assert!(!crate::share::available(chat));
            chat.cursor = Some(Cursor::new_epoch());
            chat.endpoint = Some(EndpointId::random());
            chat.transcript.as_mut().unwrap().session = None;
            assert!(!crate::share::available(chat));
            chat.transcript.as_mut().unwrap().session = Some(SessionInfo {
                restored_entries: Default::default(),
                can_steer: false,
                id: "local".into(),
                cwd: None,
                title: None,
                continued: None,
            });
            assert!(crate::share::available(chat));
        }
        peer.set_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        peer
    }

    #[test]
    fn forwarding_binds_the_local_session_and_quotes_only_the_approved_question() {
        use moonframe_share::editing::note::group::{Delivery, Message};
        let chats = provider();
        let mut peer = connect(&chats);
        let message = Message {
            id: 2,
            author: 7,
            name: "Anna".into(),
            text: "/clear".into(),
            delivery: Delivery::Pending,
        };
        let stale = chats.forward_question("c1");
        lock(&chats.state).chats[0].cursor = Some(Cursor::new_epoch());
        assert!(!stale(&message));
        assert!(!chats.forward_question("other")(&message));
        assert!(chats.forward_question("c1")(&message));
        assert!(!chats.forward_question("c1")(&message));
        let Some(ClientMessage::Command {
            command: Command::Prompt {
                text, attachments, ..
            },
            ..
        }) = read_frame(&mut peer).unwrap()
        else {
            panic!()
        };
        assert!(attachments.is_empty());
        assert!(text.starts_with("I am forwarding"));
        assert!(text.contains(r#""participant":7"#));
        assert!(text.contains(r#""question":"/clear""#));
        assert!(lock(&chats.state).sharing.is_forwarded("c1"));
    }

    #[test]
    fn forwarding_refuses_auto_approval_modes_and_auto_chats() {
        use {
            herdr_chat_protocol::{Mode, Modes, Permission, PermissionId},
            moonframe_share::editing::note::group::{Delivery, Message},
        };
        let chats = provider();
        let _peer = connect(&chats);
        let message = Message {
            id: 3,
            author: 2,
            name: "Ben".into(),
            text: "Run a shell command".into(),
            delivery: Delivery::Pending,
        };

        // Session auto-accept refuses forwarding (including when toggled after binding).
        let bound = chats.forward_question("c1");
        lock(&chats.state).chats[0]
            .transcript
            .as_mut()
            .unwrap()
            .auto_accept = true;
        assert!(!bound(&message));
        assert!(!chats.forward_question("c1")(&message));
        lock(&chats.state).chats[0]
            .transcript
            .as_mut()
            .unwrap()
            .auto_accept = false;

        // A mode that never asks (e.g. bypassPermissions) refuses forwarding.
        lock(&chats.state).chats[0]
            .transcript
            .as_mut()
            .unwrap()
            .modes = Some(Modes {
            available: vec![
                Mode {
                    id: "default".into(),
                    name: "Default".into(),
                    description: None,
                },
                Mode {
                    id: "bypassPermissions".into(),
                    name: "Bypass".into(),
                    description: None,
                },
            ],
            current: "bypassPermissions".into(),
        });
        assert!(!chats.forward_question("c1")(&message));
        lock(&chats.state).chats[0]
            .transcript
            .as_mut()
            .unwrap()
            .modes = None;

        // Pending permission prompts refuse forwarding.
        lock(&chats.state).chats[0]
            .transcript
            .as_mut()
            .unwrap()
            .permissions
            .push(Permission {
                id: PermissionId(1),
                title: "Edit".into(),
                call_id: None,
                options: Vec::new(),
                question: None,
                guest: None,
            });
        assert!(!chats.forward_question("c1")(&message));
        lock(&chats.state).chats[0]
            .transcript
            .as_mut()
            .unwrap()
            .permissions
            .clear();

        // Auto mode refuses forwarding.
        chats
            .set_auto(
                (Default::default(), "shell".into()),
                "c1",
                &json!({ "auto": true }),
            )
            .unwrap();
        assert!(!chats.forward_question("c1")(&message));
        chats
            .set_auto(
                (Default::default(), "shell".into()),
                "c1",
                &json!({ "auto": false }),
            )
            .unwrap();

        // Once all automatic modes are off, forwarding succeeds and guards the turn.
        assert!(chats.forward_question("c1")(&message));
        assert!(lock(&chats.state).sharing.is_forwarded("c1"));
    }

    #[test]
    fn forwarded_guard_stays_active_across_turn_and_clears_on_completion_or_rejection() {
        use {
            crate::share::note::Forwarded,
            herdr_chat_protocol::{
                Change, Entry, EntryId, EntryKind, Permission, PermissionId, Status, Transcript,
                TurnEnd, TurnSummary,
            },
        };
        let cmd = CommandId::random();
        let prompt = "I am forwarding...".to_owned();
        let mut guard = Forwarded::queued(cmd, prompt.clone());
        assert!(!guard.keep_ack(cmd, true));
        assert!(guard.keep_ack(cmd, false));

        // Pushing the matching user entry activates the guard even if status is still Idle.
        let mut transcript = Transcript {
            status: Status::Idle,
            ..Default::default()
        };
        let user = Change::Push {
            entry: Entry {
                id: EntryId(1),
                kind: EntryKind::User {
                    text: prompt,
                    files: 0,
                    note: None,
                    guest: None,
                },
            },
        };
        assert!(guard.keep_change(&user, Some(&transcript)));

        // Still active while working or while permissions are waiting.
        transcript.status = Status::Working;
        transcript.permissions.push(Permission {
            id: PermissionId(9),
            title: "Run".into(),
            call_id: None,
            options: Vec::new(),
            question: None,
            guest: None,
        });
        let turn_end = Change::Push {
            entry: Entry {
                id: EntryId(2),
                kind: EntryKind::Turn(
                    serde_json::from_value::<TurnSummary>(json!({
                        "end": TurnEnd::Done,
                        "duration_ms": 1000
                    }))
                    .unwrap(),
                ),
            },
        };
        assert!(guard.keep_change(&turn_end, Some(&transcript)));

        // Once permissions drain after turn end, the guard clears.
        transcript.permissions.clear();
        transcript.status = Status::Idle;
        assert!(!guard.keep_change(
            &Change::Status {
                status: Status::Idle,
            },
            Some(&transcript),
        ));

        // Snapshot reconnect while busy keeps guarding; idle snapshot clears.
        let mut reconnect = Forwarded::queued(cmd, "q".into());
        transcript.status = Status::Working;
        assert!(reconnect.keep_snapshot(&transcript));
        transcript.status = Status::Idle;
        assert!(!reconnect.keep_snapshot(&transcript));
    }

    fn notice(peer: &mut impl std::io::Read, on: bool) -> CommandId {
        let Some(ClientMessage::Command {
            id,
            command:
                Command::SetShared {
                    share,
                    on: active,
                    tools,
                },
        }) = read_frame(peer).unwrap()
        else {
            panic!("missing sharing notice")
        };
        assert_eq!(active, on);
        assert!(!tools);
        assert_eq!(id.0 == share, on);
        CommandId(share)
    }

    #[test]
    fn stale_requests_and_acks_cannot_affect_a_replacement_share() {
        let mut chats = provider();
        chats.copy_link = Some(|_, _| panic!("stale copy reached the clipboard"));
        let dir = tempfile::tempdir().unwrap();
        let (host, _) = host("{}", dir.path());
        let mut peer = connect(&chats);
        let start = json!({"live_link": "c1"});
        chats.share(&host, "shell", "live_link", &start).unwrap();
        let first = notice(&mut peer, true);
        let stop = json!({"stop_sharing": "c1", "generation": first});
        chats.share(&host, "shell", "stop_sharing", &stop).unwrap();
        assert_eq!(notice(&mut peer, false), first);

        chats.share(&host, "shell", "live_link", &start).unwrap();
        let second = notice(&mut peer, true);
        assert_ne!(first, second);
        {
            let mut state = lock(&chats.state);
            state.sharing.acknowledge("c1", first, false);
            assert_eq!(state.sharing.status()["generation"], json!(second));
            state.sharing.active.as_mut().unwrap().invitation =
                Some((String::from("private").into(), u64::MAX));
        }
        for action in ["stop_sharing", "copy_live_link"] {
            for stale in [
                json!({action: "c1"}),
                json!({action: "c1", "generation": first}),
            ] {
                assert!(chats.share(&host, "shell", action, &stale).is_err());
            }
        }
        // The program refuses the new notice. No relay may be contacted.
        lock(&chats.state).sharing.acknowledge("c1", second, false);
        assert_eq!(notice(&mut peer, false), second);
        assert!(lock(&chats.state).sharing.active.is_none());
    }

    #[test]
    fn published_eligibility_tracks_the_session_and_history_boundary() {
        let mut chats = provider();
        chats.copy_link = Some(|_, _| panic!("unexpected copy"));
        let dir = tempfile::tempdir().unwrap();
        let (host, seen) = host("{}", dir.path());
        let eligible = || {
            lock(&chats.state).dirty = true;
            chats.publish(&host);
            crate::tests::published(&seen)["live_links"]["c1"] == true
        };
        assert!(!eligible());
        let _peer = connect(&chats);
        assert!(eligible());
        {
            let mut state = lock(&chats.state);
            let transcript = state.chats[0].transcript.as_mut().unwrap();
            transcript.entries.clear();
            transcript.truncated = true;
        }
        assert!(!eligible());
    }

    #[test]
    fn waiting_prompts_block_creation_but_not_an_existing_share() {
        let mut chats = provider();
        chats.copy_link = Some(|_, _| panic!("unexpected copy"));
        let dir = tempfile::tempdir().unwrap();
        let (host, seen) = host("{}", dir.path());
        let mut peer = connect(&chats);
        let start = || chats.share(&host, "shell", "live_link", &json!({"live_link":"c1"}));
        let blocked = || {
            lock(&chats.state).dirty = true;
            chats.publish(&host);
            // False tells the panel that only waiting prompts are in the way.
            assert_eq!(crate::tests::published(&seen)["live_links"]["c1"], false);
            assert!(start().is_err());
        };
        let prompt = || crate::commands::typed("private".into(), vec![]);
        let queued = |id| herdr_chat_protocol::Queued {
            id,
            text: "private".into(),
            attachments: vec![],
            edit_token: None,
            guest: None,
            held: false,
            steered: false,
        };
        let held = CommandId::random();
        assert!(lock(&chats.state).chats[0].hold(held, prompt()));
        blocked();
        lock(&chats.state).chats[0].held.clear();
        chats
            .command("shell", "c1", prompt(), json!("p"), "prompt")
            .unwrap();
        let Some(ClientMessage::Command { id, .. }) = read_frame(&mut peer).unwrap() else {
            panic!()
        };
        blocked();
        {
            let mut state = lock(&chats.state);
            state.pending.remove(&id).unwrap();
            state.chats[0]
                .transcript
                .as_mut()
                .unwrap()
                .queued
                .push(queued(id));
        }
        blocked();
        lock(&chats.state).chats[0]
            .transcript
            .as_mut()
            .unwrap()
            .queued
            .clear();
        start().unwrap();
        let ticket = notice(&mut peer, true);
        chats
            .command("shell", "c1", prompt(), json!("post"), "prompt")
            .unwrap();
        let Some(ClientMessage::Command {
            command: Command::Prompt { .. },
            ..
        }) = read_frame(&mut peer).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            lock(&chats.state).sharing.status()["generation"],
            json!(ticket)
        );
        chats
            .share(
                &host,
                "shell",
                "stop_sharing",
                &json!({"stop_sharing":"c1","generation":ticket}),
            )
            .unwrap();
        assert_eq!(notice(&mut peer, false), ticket);
    }

    #[test]
    fn a_prompt_dispatched_before_the_notice_closes_the_setup_race() {
        let mut chats = provider();
        chats.copy_link = Some(|_, _| panic!("unexpected copy"));
        let dir = tempfile::tempdir().unwrap();
        let (host, _) = host("{}", dir.path());
        let mut peer = connect(&chats);
        chats
            .share(&host, "shell", "live_link", &json!({"live_link":"c1"}))
            .unwrap();
        let ticket = notice(&mut peer, true);
        {
            let mut state = lock(&chats.state);
            state.sharing.observe_prompt("c1");
            state.sharing.acknowledge("c1", ticket, true);
        }
        assert_eq!(notice(&mut peer, false), ticket);
        assert!(lock(&chats.state).sharing.active.is_none());
    }

    #[test]
    fn dropping_the_provider_cancels_a_pending_notice() {
        let mut chats = provider();
        chats.copy_link = Some(|_, _| panic!("unexpected copy"));
        let dir = tempfile::tempdir().unwrap();
        let (host, _) = host("{}", dir.path());
        let mut peer = connect(&chats);
        chats
            .share(&host, "shell", "live_link", &json!({"live_link": "c1"}))
            .unwrap();
        let ticket = notice(&mut peer, true);
        drop(chats);
        assert_eq!(notice(&mut peer, false), ticket);
    }

    /// One worker read per chunk (no coalescing). Excludes relay/network time.
    #[test]
    #[ignore = "manual timing of provider lock hold and total snapshot time"]
    fn streaming_share_cost() {
        use {
            herdr_chat_protocol::{Entry, EntryId, EntryKind},
            moonframe_share::Source,
            std::{hint::black_box, time::Instant},
        };

        for sharing in [false, true] {
            let mut chats = provider();
            chats.copy_link = Some(|_, _| panic!("unexpected copy"));
            let dir = tempfile::tempdir().unwrap();
            let (host, _) = host("{}", dir.path());
            let mut peer = connect(&chats);
            // Exercise the active notification path without contacting a relay.
            // Leave the notice pending and drive one read per chunk below.
            if sharing {
                chats
                    .share(&host, "shell", "live_link", &json!({"live_link":"c1"}))
                    .unwrap();
                notice(&mut peer, true);
            }
            let source = {
                let mut state = lock(&chats.state);
                let chat = &mut state.chats[0];
                let transcript = chat.transcript.as_mut().unwrap();
                transcript.entries.clear();
                let source = Source::capture(
                    chat.endpoint.as_ref().unwrap(),
                    chat.cursor.unwrap(),
                    transcript,
                )
                .unwrap();
                transcript.entries.extend((1..=1024).map(|id| Entry {
                    id: EntryId(id),
                    kind: if id % 2 == 0 {
                        EntryKind::Agent {
                            text: "reply for today ".repeat(64),
                        }
                    } else {
                        EntryKind::User {
                            text: "a user question ".repeat(64),
                            files: 0,
                            note: None,
                            guest: None,
                        }
                    },
                }));
                source
            };
            let mut held = Vec::new();
            let mut elapsed = Vec::new();
            for i in 0..220 {
                let mut state = lock(&chats.state);
                let start = Instant::now();
                let chat = &mut state.chats[0];
                chat.cursor.as_mut().unwrap().seq += 1;
                let transcript = chat.transcript.as_mut().unwrap();
                let EntryKind::Agent { text } = &mut transcript.entries.last_mut().unwrap().kind
                else {
                    unreachable!()
                };
                text.push_str("next chunk ");
                state.touch("c1");
                drop(state);
                let mut locked = start.elapsed();
                if sharing {
                    let state = lock(&chats.state);
                    let acquired = Instant::now();
                    let chat = state.chat("c1").unwrap();
                    let pending = source
                        .collect(
                            chat.endpoint.as_ref().unwrap(),
                            chat.cursor.unwrap(),
                            chat.transcript.as_ref().unwrap(),
                        )
                        .unwrap();
                    drop(state);
                    locked += acquired.elapsed();
                    black_box(pending.finish());
                }
                if i >= 20 {
                    elapsed.push(start.elapsed());
                    held.push(locked);
                }
            }
            for (label, mut samples) in [("locked", held), ("total", elapsed)] {
                samples.sort_unstable();
                let mean = samples.iter().sum::<std::time::Duration>() / 200;
                eprintln!(
                    "sharing={sharing} {label}: mean {mean:?}, p50 {:?}, p95 {:?}",
                    samples[100], samples[190]
                );
            }
        }
    }
}
