use {
    super::*,
    crate::auto::tests::windowed,
    herdr_chat_protocol::{ClientMessage, Entry, Permission, TurnSummary, read_frame},
    moonframe_channels::Hearing,
    std::sync::Arc,
};

struct Rig {
    chats: Chats,
    host: Handle,
    server: sheprd_client::private_endpoint::Reader,
    hub: Hub,
    told: Arc<Mutex<Vec<Told>>>,
    _hearing: Hearing,
    _dir: tempfile::TempDir,
}

/// A live chat `c1` of the shell's, which a channel `test` talks with.
fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, server) = windowed(dir.path());
    crate::versions::watch(&chats.state, &host);
    let hub = Hub::default();
    chats.channels = Channels::at(
        &json!({ "channels": "user:mods/window-*" }),
        &host,
        hub.clone(),
    );
    let told = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&told);
    let hearing = hub.hear("test", move |told| kept.lock().unwrap().push(told));
    let mut state = lock(&chats.state);
    let transcript = state.chats[0].transcript.as_mut().unwrap();
    transcript.session = serde_json::from_value(json!({ "id": "s1", "cwd": "/w" })).unwrap();
    drop(state);
    Rig {
        chats,
        host,
        server,
        hub,
        told,
        _hearing: hearing,
        _dir: dir,
    }
}

impl Rig {
    fn ask(&mut self, text: &str) {
        assert!(self.hub.ask("test", Ask::Prompt {
            chat: Some("c1".to_owned()),
            text: text.to_owned(),
        }));
        self.tick();
    }

    fn tick(&mut self) {
        let host = self.host.clone();
        self.chats.tick_channels(&host);
    }

    fn command(&mut self) -> Command {
        let Some(ClientMessage::Command { command, .. }) = read_frame(&mut self.server).unwrap()
        else {
            panic!("a command")
        };
        command
    }

    fn transcript(&self, change: impl FnOnce(&mut Transcript)) {
        change(
            lock(&self.chats.state).chats[0]
                .transcript
                .as_mut()
                .unwrap(),
        );
    }

    fn push(&self, kind: EntryKind) {
        self.transcript(|transcript| {
            let id = EntryId(transcript.entries.last().map_or(1, |entry| entry.id.0 + 1));
            transcript.entries.push(Entry { id, kind });
        });
    }

    fn told(&self) -> Vec<Told> {
        std::mem::take(&mut self.told.lock().unwrap())
    }
}

fn user(text: &str) -> EntryKind {
    EntryKind::User {
        text: text.to_owned(),
        files: 0,
        note: None,
        guest: None,
    }
}

fn agent(text: &str) -> EntryKind {
    EntryKind::Agent {
        text: text.to_owned(),
    }
}

fn turn(end: TurnEnd) -> EntryKind {
    let summary = json!({ "end": end, "duration_ms": 1000 });
    EntryKind::Turn(serde_json::from_value::<TurnSummary>(summary).unwrap())
}

fn asked(id: u64, title: &str) -> Permission {
    serde_json::from_value(json!({ "id": id, "options": [], "title": title })).unwrap()
}

#[test]
fn a_prompt_goes_to_its_chat_and_the_answer_comes_back_once() {
    let mut rig = rig();
    rig.ask("What is next?");
    let Command::Prompt { text, origin, .. } = rig.command() else {
        panic!("a prompt")
    };
    let (context, prompt) = moonframe_chat_view::unframe(&text);
    assert_eq!(prompt, "What is next?");
    assert!(context.unwrap().starts_with("The user is away"));
    assert_eq!(origin.unwrap().device, Device::Other);
    assert!(rig.told().is_empty());

    // The same words from before, and what others say, are not the answer.
    rig.push(user(&text));
    rig.push(agent("Two things."));
    rig.transcript(|transcript| transcript.status = Status::Working);
    rig.tick();
    assert!(rig.told().is_empty());
    rig.push(agent("A review, and dinner.\n::next Move the dinner"));
    rig.push(turn(TurnEnd::Done));
    rig.transcript(|transcript| transcript.status = Status::Idle);
    rig.tick();
    let text = "Two things.\n\nA review, and dinner.".to_owned();
    assert_eq!(rig.told(), [Told::Answer { text, more: false }]);
    // What is said in the app after that stays there.
    rig.push(user("And here?"));
    rig.push(agent("Only here."));
    rig.push(turn(TurnEnd::Done));
    rig.tick();
    assert!(rig.told().is_empty());
}

#[test]
fn nothing_is_sent_to_a_chat_that_never_asks() {
    let mut rig = rig();
    rig.transcript(|transcript| transcript.auto_accept = true);
    rig.ask("Delete it all");
    let told = rig.told();
    assert!(
        matches!(&told[..], [Told::Problem { why, more: false }] if why.contains("without asking")),
        "{told:?}"
    );
    rig.transcript(|transcript| {
        transcript.auto_accept = false;
        transcript.modes = serde_json::from_value(json!({
            "available": [{ "id": "bypassPermissions", "name": "Bypass" }],
            "current": "bypassPermissions",
        }))
        .unwrap();
    });
    rig.ask("Delete it all");
    assert!(matches!(&rig.told()[..], [Told::Problem { .. }]));
    // The next thing the chat hears is what comes once it asks again.
    rig.transcript(|transcript| transcript.modes = None);
    rig.ask("Hello");
    assert!(matches!(rig.command(), Command::Prompt { text, .. } if text.ends_with("Hello")));
}

#[test]
fn a_shell_command_is_only_words_and_a_slash_command_is_refused() {
    let mut rig = rig();
    rig.chats.runs = true;
    rig.ask("!rm -rf /");
    assert!(
        matches!(rig.command(), Command::Prompt { text, .. } if text.starts_with("<app-context"))
    );
    rig.ask("/clear");
    assert!(matches!(&rig.told()[..], [Told::Problem {
        more: true,
        ..
    }]));
}

#[test]
fn what_the_agent_asks_is_told_once_and_not_answered() {
    let mut rig = rig();
    rig.ask("Run the tests");
    let Command::Prompt { text, .. } = rig.command() else {
        panic!("a prompt")
    };
    rig.push(user(&text));
    rig.transcript(|transcript| {
        transcript.status = Status::Working;
        transcript.permissions = vec![asked(7, "npm test")];
    });
    rig.tick();
    // It may be one the app answers itself.
    assert!(rig.told().is_empty());
    for asked in &mut rig.chats.channels.talks[0].asked {
        asked.1 -= SETTLES;
    }
    rig.tick();
    rig.tick();
    let told = rig.told();
    assert!(
        matches!(&told[..], [Told::Asks { what, question: false, .. }] if what == "npm test"),
        "{told:?}"
    );
    rig.transcript(|transcript| transcript.permissions.clear());
    rig.tick();
    assert_eq!(rig.told(), [Told::Working]);
}

#[test]
fn stopping_and_a_refusal_are_told() {
    let mut rig = rig();
    let stop = || Ask::Stop {
        chat: "c1".to_owned(),
    };
    assert!(rig.hub.ask("test", stop()));
    rig.tick();
    let nothing = "Nothing is running.".to_owned();
    assert_eq!(rig.told(), [Told::Problem {
        why: nothing,
        more: false
    }]);
    rig.ask("Go on");
    let Command::Prompt { text, .. } = rig.command() else {
        panic!("a prompt")
    };
    rig.push(user(&text));
    rig.transcript(|transcript| transcript.status = Status::Working);
    assert!(rig.hub.ask("test", stop()));
    rig.tick();
    assert!(matches!(rig.command(), Command::Cancel));
    rig.push(turn(TurnEnd::Cancelled));
    rig.tick();
    let why = "Stopped.".to_owned();
    assert_eq!(rig.told(), [Told::Problem { why, more: false }]);
}

#[test]
fn a_chat_that_ended_or_went_is_said() {
    let mut rig = rig();
    rig.ask("Hello");
    let _ = rig.command();
    lock(&rig.chats.state).chats.clear();
    rig.tick();
    let told = rig.told();
    assert!(
        matches!(&told[..], [Told::Problem { why, more: false }] if why.contains("deleted")),
        "{told:?}"
    );
    assert!(rig.chats.channels.talks.is_empty());
}

#[test]
fn the_brief_comes_with_the_first_prompt_from_a_view() {
    let mut rig = rig();
    lock(&rig.chats.state).chats[0].unbriefed = true;
    rig.ask("Hello");
    let _ = rig.command();
    assert!(lock(&rig.chats.state).chats[0].unbriefed);
    let view = crate::commands::typed("Now a map".to_owned(), Vec::new());
    rig.chats
        .command("shell/agent-chat#talk-1", "c1", view, json!("p"), "prompt")
        .unwrap();
    assert!(!lock(&rig.chats.state).chats[0].unbriefed);
}

#[test]
fn an_answer_to_a_channel_reaches_no_mod() {
    let refused = json!({ "ok": true });
    assert!(answered("shell/channel:nobody", &refused));
    assert!(!answered("shell", &refused));
    assert!(!is_from("window-1/channel:test") && is_from("shell/channel:test"));
}

#[test]
fn an_answer_for_who_left_is_told_to_nobody() {
    let mut rig = rig();
    rig.ask("What is next?");
    let Command::Prompt { text, .. } = rig.command() else {
        panic!("a prompt")
    };
    assert!(rig.hub.ask("test", Ask::Leave));
    rig.push(user(&text));
    rig.push(agent("Two things."));
    rig.push(turn(TurnEnd::Done));
    rig.tick();
    assert!(rig.told().is_empty());
}
