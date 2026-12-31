//! Replies are private to the guarded note panel and its originating
//! window. Neither note text nor invitations are published in app.chat.

use {
    crate::{
        Chats, send_to,
        share::{name, relays},
    },
    herdr_chat_protocol::CommandId,
    moonframe_providers::{Handle, Origin, to_json},
    moonframe_share::editing::note::{Command, Event, Session},
    secrecy::{ExposeSecret, SecretString},
    serde_json::{Value, json},
    std::{
        sync::mpsc::{RecvTimeoutError, TryRecvError},
        time::Instant,
    },
};

const PANEL: &str = "shell/shared-note#live";

pub(crate) struct Active {
    generation: CommandId,
    origin: Origin,
    session: Session,
}

impl Chats {
    pub(crate) fn stop_note(&mut self) {
        if let Some(active) = self.note.take() {
            self.closing_notes
                .retain(|done| matches!(done.try_recv(), Err(TryRecvError::Empty)));
            self.closing_notes.push(active.session.stop());
        }
    }

    // Include panels dismissed just before quit. All workers share one
    // deadline inside the native provider shutdown grace period.
    pub(crate) fn finish_notes(&mut self, deadline: Instant) {
        for done in self.closing_notes.drain(..) {
            if matches!(
                done.recv_timeout(deadline.saturating_duration_since(Instant::now())),
                Err(RecvTimeoutError::Timeout)
            ) {
                tracing::warn!("Shared note cleanup still pending at shutdown");
                break;
            }
        }
    }

    pub(crate) fn heard_note(&mut self, host: &Handle, from: &str, msg: &Value) -> bool {
        if from.is_empty()
            && msg.get("closed").is_some()
            && self
                .note
                .as_ref()
                .is_some_and(|active| active.origin == host.origin())
        {
            self.stop_note();
            // The remaining window cleanup still needs this message.
            return false;
        }
        if msg.get("note").is_none() || !from.ends_with("/shared-note#live") {
            return false;
        }
        self.note(host, from, msg);
        true
    }

    fn note(&mut self, host: &Handle, from: &str, msg: &Value) {
        if from != PANEL || !self.starters.allows("shell") {
            return;
        }
        let origin = host.origin();
        let action = msg["note"].as_str().unwrap_or_default();
        if action == "name" {
            send_to(
                host,
                origin,
                PANEL,
                &json!({"suggested":name::suggestion().unwrap_or_default()}),
            );
            return;
        }
        if matches!(action, "start" | "join") {
            if let Err(reason) = self.open_note(host, msg, action == "join") {
                send_to(host, origin, PANEL, &json!({"failed":reason}));
            }
            return;
        }
        let Some(active) = self.note.as_ref() else {
            return;
        };
        if origin != active.origin || msg["generation"] != json!(active.generation) {
            return;
        }
        let command = match action {
            "stop" => {
                self.stop_note();
                return;
            },
            "invite" => Command::Invite,
            "input" => {
                let Ok(input) = serde_json::from_value(msg["input"].clone()) else {
                    return;
                };
                Command::Input(input)
            },
            _ => return,
        };
        if active.session.send(command).is_err() {
            self.stop_note();
        }
    }

    fn open_note(&mut self, host: &Handle, msg: &Value, joining: bool) -> Result<(), &'static str> {
        let origin = host.origin();
        if let Some(active) = &self.note
            && !active.session.ended()
        {
            return Err("A shared note is already open. Leave that note first.");
        }
        let copy = self
            .copy_link
            .ok_or("Shared notes need the desktop clipboard.")?;
        let relays =
            relays(&to_json(host.settings())).map_err(|_| "Check your private relay settings.")?;
        let link = if joining {
            let text = msg["link"].as_str().ok_or("Paste an invitation.")?.trim();
            if text.is_empty() || text.len() > 4096 {
                return Err("Check the invitation.");
            }
            Some(SecretString::from(text.to_owned()))
        } else {
            None
        };
        let name = msg["name"].as_str().unwrap_or_default().trim().to_owned();
        if name.is_empty() || name.len() > 64 || name.chars().any(char::is_control) {
            return Err("Choose a display name up to 64 bytes.");
        }
        self.stop_note();
        let generation = CommandId::random();
        let host = host.clone();
        send_to(&host, origin, PANEL, &json!({"opening":generation}));
        let session = Session::start(relays, name, link, move |event| {
            let mut answer = match event {
                Event::Frame(frame) => json!({"frame":frame}),
                Event::InviteFailed => json!({"copied":false}),
                Event::Invitation(invitation) => {
                    let host = host.clone();
                    copy(
                        invitation.link.expose_secret().to_owned(),
                        Box::new(move |ok| {
                            let ok = invitation.finish(ok);
                            send_to(
                                &host,
                                origin,
                                PANEL,
                                &json!({"generation":generation,"copied":ok}),
                            );
                        }),
                    );
                    return;
                },
                Event::RevocationFailed(reason) => {
                    tracing::warn!(
                        ?reason,
                        "Shared note ended without relay revocation confirmation"
                    );
                    return;
                },
                Event::Ended => json!({"ended":true}),
            };
            answer["generation"] = json!(generation);
            send_to(&host, origin, PANEL, &answer);
        })
        .map_err(|_| "Could not start a shared note.")?;
        self.note = Some(Active {
            generation,
            origin,
            session,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use {
        crate::{
            Chats,
            tests::{host, message, published, replies},
        },
        moonframe_providers::Native,
    };
    #[test]
    #[allow(clippy::unwrap_used)]
    fn provider_shutdown_waits_for_open_and_recently_dismissed_notes() {
        use {
            crate::share::note::Active,
            herdr_chat_protocol::CommandId,
            moonframe_share::editing::note::{Event, Session},
            std::{sync::mpsc, time::Duration},
        };

        let wait = Duration::from_secs(3);
        for dismissed in [false, true] {
            let (ending, ended) = mpsc::channel();
            let (release, gate) = mpsc::channel();
            // No relays: setup ends locally. Hold the final notification so
            // shutdown cannot rely on an already closed command channel.
            let session = Session::start(Vec::new(), "Anna".into(), None, move |event| {
                assert!(matches!(event, Event::Ended));
                ending.send(()).unwrap();
                gate.recv_timeout(wait).unwrap();
            })
            .unwrap();
            let mut chats = Chats::with_link_copy(|_, _| panic!("unexpected invitation"));
            chats.note = Some(Active {
                generation: CommandId::random(),
                origin: Default::default(),
                session,
            });
            ended.recv_timeout(wait).unwrap();
            if dismissed {
                chats.stop_note();
                assert!(chats.note.is_none());
            }
            let (closing, started) = mpsc::channel();
            let (done, finished) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                closing.send(()).unwrap();
                drop(chats);
                done.send(()).unwrap();
            });
            started.recv_timeout(wait).unwrap();
            assert_eq!(
                finished.recv_timeout(Duration::from_millis(75)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            release.send(()).unwrap();
            finished.recv_timeout(wait).unwrap();
            worker.join().unwrap();
        }
    }

    #[test]
    fn only_desktop_providers_serving_the_shell_advertise_shared_notes() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        for (clipboard, allowed) in [(false, true), (true, false), (true, true)] {
            let starters = if allowed {
                "shell"
            } else {
                "other"
            };
            let (host, seen) = host(&format!(r#"{{"starters":["{starters}"]}}"#), dir.path());
            let mut chats = if clipboard {
                Chats::with_link_copy(|_, _| panic!("no invitation"))
            } else {
                Chats::default()
            };
            chats.starters = moonframe_providers::Mods::from_settings(host.settings(), "starters");
            crate::lock(&chats.state).dirty = true;
            chats.publish(&host);
            assert_eq!(
                published(&seen)["shared_notes"] == true,
                clipboard && allowed
            );
        }
        Ok(())
    }

    #[test]
    fn only_the_guarded_note_panel_can_open_or_request_a_name() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (host, seen) = host(r#"{"starters":["shell"],"share_relay":{}}"#, dir.path());
        let mut chats = Chats::with_link_copy(|_, _| panic!("no invitation"));
        chats.starters = moonframe_providers::Mods::from_settings(host.settings(), "starters");
        for from in [
            "shell",
            "window-1/shared-note#live",
            "shell/shared-note#other",
            "shell/shared-note#live/child",
        ] {
            chats.receive(&host, from, message(r#"{"note":"name"}"#));
            chats.receive(&host, from, message(r#"{"note":"start"}"#));
        }
        assert!(replies(&seen).is_empty());
        chats.receive(
            &host,
            crate::share::note::PANEL,
            message(r#"{"note":"name"}"#),
        );
        chats.receive(
            &host,
            crate::share::note::PANEL,
            message(r#"{"note":"start","name":"Anna"}"#),
        );
        let answers = replies(&seen);
        assert!(answers[0].get("suggested").is_some());
        assert!(
            answers[1]["failed"]
                .as_str()
                .is_some_and(|reason| reason.contains("relay"))
        );
        assert!(chats.note.is_none());
        Ok(())
    }
}
