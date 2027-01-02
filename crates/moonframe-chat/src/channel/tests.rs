use {
    super::*,
    crate::auto::tests::windowed,
    herdr_chat_protocol::{ClientMessage, CommandId, Entry, Permission, TurnSummary, read_frame},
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
    let rig = unkept();
    crate::versions::watch(&rig.chats.state, &rig.host);
    rig
}

/// One whose last turn left a window that is not kept yet.
fn unkept() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, server) = windowed(dir.path());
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
    transcript.modes = in_mode("default");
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
            place: c1(),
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

fn in_mode(id: &str) -> Option<herdr_chat_protocol::Modes> {
    serde_json::from_value(json!({
        "available": [{ "id": id, "name": id }], "current": id,
    }))
    .unwrap()
}

fn c1() -> Place {
    Place {
        thread: 1,
        chat: Some("c1".to_owned()),
    }
}

/// What a sent prompt says to the agent.
fn framed(command: Command) -> String {
    let Command::Prompt { text, .. } = command else {
        panic!("a prompt")
    };
    text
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
    });
    // Nor to one that may not: Pi has no modes, and Codex's `configured` is
    // what its own settings say.
    for (agent, mode) in [
        ("claude", in_mode("bypassPermissions")),
        ("claude", None),
        ("codex", in_mode("configured")),
        ("codex", in_mode("full-access")),
        ("gemini", in_mode("yolo")),
        ("pi", None),
        ("opencode", in_mode("default")),
    ] {
        lock(&rig.chats.state).chats[0].agent = agent.to_owned();
        rig.transcript(|transcript| transcript.modes = mode);
        rig.ask("Delete it all");
        assert!(matches!(&rig.told()[..], [Told::Problem { .. }]), "{agent}");
    }
    // The next thing the chat hears is what comes once it asks again.
    lock(&rig.chats.state).chats[0].agent = "codex".to_owned();
    rig.transcript(|transcript| transcript.modes = in_mode("read-only"));
    rig.ask("Hello");
    assert!(matches!(rig.command(), Command::Prompt { text, .. } if text.ends_with("Hello")));
}

#[test]
fn a_chat_that_only_edits_unasked_takes_prompts() {
    for (agent, mode) in [
        ("claude", "acceptEdits"),
        ("codex", "auto"),
        ("gemini", "autoEdit"),
    ] {
        let mut rig = rig();
        lock(&rig.chats.state).chats[0].agent = agent.to_owned();
        rig.transcript(|transcript| transcript.modes = in_mode(mode));
        rig.ask("Fix it");
        assert!(rig.told().is_empty(), "{agent}");
        assert!(framed(rig.command()).ends_with("Fix it"), "{agent}");
    }
}

/// Has new chats start with `agent`.
fn starts_with(rig: &Rig, agent: &str) {
    lock(&rig.chats.state).default_agent = crate::recent::DefaultAgent::Named(agent.to_owned());
}

#[test]
fn where_the_usual_agent_never_asks_one_here_that_can_is_taken() {
    let rig = rig();
    starts_with(&rig, "pi");
    let taken = |agents: &[&str]| {
        lock(&rig.chats.state).agents = agents.iter().map(|&agent| agent.to_owned()).collect();
        let mut start = json!({ "start": "" });
        let agent = rig.chats.channel_agent(&mut start);
        (agent, start)
    };
    let (agent, start) = taken(&["pi", "copilot", "codex", "claude"]);
    assert_eq!(agent.unwrap(), "codex");
    assert_eq!(start, json!({ "start": "codex", "mode": "read-only" }));
    let (agent, start) = taken(&["pi", "copilot"]);
    assert!(agent.unwrap_err().starts_with("Pi can run commands"));
    assert_eq!(start, json!({ "start": "" }));
    // One that can is not passed over for another.
    starts_with(&rig, "claude");
    let (agent, _) = taken(&["codex", "claude"]);
    assert_eq!(agent.unwrap(), "claude");
}

#[test]
fn no_chat_starts_with_an_agent_that_never_asks() {
    let mut rig = rig();
    starts_with(&rig, "pi");
    assert!(rig.hub.ask("test", Ask::Prompt {
        place: Place {
            thread: 9,
            chat: None
        },
        text: "Delete it all".to_owned(),
    }));
    rig.tick();
    let told = rig.told();
    assert!(
        matches!(&told[..], [Told::Problem { why, more: false }] if why.starts_with("Pi can run commands")),
        "{told:?}"
    );
    assert_eq!(lock(&rig.chats.state).chats.len(), 1);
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
    let stop = || Ask::Stop { place: c1() };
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
fn a_prompt_waits_for_the_window_where_it_can_be_taken_back() {
    let mut rig = unkept();
    rig.ask("Build it");
    assert_eq!(rig.chats.channels.talks[0].waits, ["Build it"]);
    assert!(lock(&rig.chats.state).chats[0].held.is_empty());
    assert!(rig.hub.ask("test", Ask::Leave));
    // As the provider's own tick has it: what the chat holds goes first.
    crate::versions::watch(&rig.chats.state, &rig.host);
    rig.chats.send_held(&rig.host);
    rig.tick();
    assert!(lock(&rig.chats.state).pending.is_empty());
    rig.ask("Another");
    assert!(framed(rig.command()).ends_with("Another"));

    let mut rig = unkept();
    rig.ask("Build it");
    rig.ask("And red");
    crate::versions::watch(&rig.chats.state, &rig.host);
    rig.tick();
    assert!(framed(rig.command()).ends_with("Build it"));
    assert!(framed(rig.command()).ends_with("And red"));
}

#[test]
fn a_mode_that_no_longer_asks_stops_a_prompt_that_waits_for_the_window() {
    let mut rig = unkept();
    rig.ask("Build it");
    rig.transcript(|transcript| transcript.modes = in_mode("bypassPermissions"));
    crate::versions::watch(&rig.chats.state, &rig.host);
    rig.tick();
    assert!(lock(&rig.chats.state).pending.is_empty());
    let told = rig.told();
    assert!(
        matches!(&told[..], [Told::Problem { why, .. }] if why.contains("without asking")),
        "{told:?}"
    );
}

#[test]
fn the_brief_comes_with_the_first_prompt_from_a_view() {
    let mut rig = rig();
    lock(&rig.chats.state).chats[0].unbriefed = true;
    rig.ask("Hello");
    let _ = rig.command();
    assert!(lock(&rig.chats.state).chats[0].unbriefed);
    // Nor do a plugin's poke and Auto's next step, though the shell sends them.
    let auto = moonframe_chat_view::auto::Sender::Auto;
    for text in [
        moonframe_chat_view::poke::poke("Boards", "A card moved"),
        moonframe_chat_view::auto::tell(auto, "Go on"),
    ] {
        let sent = crate::commands::typed(text, Vec::new());
        rig.chats
            .command("shell", "c1", sent, json!("p"), "prompt")
            .unwrap();
        assert!(lock(&rig.chats.state).chats[0].unbriefed);
    }
    let view = crate::commands::typed("Now a map".to_owned(), Vec::new());
    rig.chats
        .command("shell/agent-chat#talk-1", "c1", view, json!("p"), "prompt")
        .unwrap();
    assert!(!lock(&rig.chats.state).chats[0].unbriefed);
}

#[test]
fn a_prompt_taken_back_or_refused_leaves_its_brief_to_the_next() {
    let mut rig = rig();
    let from = "shell/agent-chat#talk-1";
    let send = |rig: &mut Rig, command| {
        let known: Vec<CommandId> = lock(&rig.chats.state).pending.keys().copied().collect();
        (rig.chats)
            .command(from, "c1", command, json!("p"), "prompt")
            .unwrap();
        let _ = rig.command();
        let state = lock(&rig.chats.state);
        let mut new = state.pending.keys().filter(|id| !known.contains(id));
        *new.next().unwrap()
    };
    let words = || crate::commands::typed("Now a map".to_owned(), Vec::new());
    let answered = |rig: &Rig, id, done| {
        let mut state = lock(&rig.chats.state);
        state.briefing_answered("c1", id, done);
        state.chats[0].unbriefed
    };
    lock(&rig.chats.state).chats[0].unbriefed = true;
    let first = send(&mut rig, words());
    assert!(!answered(&rig, first, true));
    // Another has no brief to give back, and one the agent has stays.
    let second = send(&mut rig, words());
    let back = send(&mut rig, Command::Unqueue { id: second });
    assert!(!answered(&rig, back, true));
    let back = send(&mut rig, Command::Unqueue { id: first });
    assert!(!answered(&rig, back, false));
    let back = send(&mut rig, Command::Unqueue { id: first });
    assert!(answered(&rig, back, true));

    let next = send(&mut rig, words());
    assert!(!lock(&rig.chats.state).chats[0].unbriefed);
    let host = rig.host.clone();
    lock(&rig.chats.state).refuse(&host, next, "no");
    assert!(lock(&rig.chats.state).chats[0].unbriefed);
}

#[test]
fn an_answer_to_a_channel_reaches_no_mod() {
    let refused = json!({ "ok": true, "reply": 1 });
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

#[test]
fn messages_sent_before_the_chat_is_known_stay_in_one() {
    let mut rig = rig();
    // As the first of them left it: the channel has not heard which chat it is.
    let started = ("test".to_owned(), 7, "c1".to_owned());
    rig.chats.channels.threads = vec![started];
    let place = || Place {
        thread: 7,
        chat: None,
    };
    let text = "And then?".to_owned();
    assert!(rig.hub.ask("test", Ask::Prompt {
        place: place(),
        text
    }));
    rig.tick();
    assert!(framed(rig.command()).ends_with("And then?"));
    assert_eq!(lock(&rig.chats.state).chats.len(), 1);
    // Another thread, or another channel, is not in it.
    let channels = &rig.chats.channels;
    let other = Place {
        thread: 8,
        chat: None,
    };
    assert_eq!(channels.chat_at("test", place()).as_deref(), Some("c1"));
    assert_eq!(channels.chat_at("test", other), None);
    assert_eq!(channels.chat_at("test-2", place()), None);
    assert!(rig.hub.ask("test", Ask::Leave));
    rig.tick();
    assert!(rig.chats.channels.threads.is_empty());
}

#[test]
fn the_same_words_twice_get_an_answer_each() {
    let mut rig = rig();
    rig.ask("Go on");
    let first = framed(rig.command());
    rig.ask("Go on");
    assert_eq!(framed(rig.command()), first);
    let answer = |text: &str, more| Told::Answer {
        text: text.to_owned(),
        more,
    };
    rig.push(user(&first));
    rig.push(agent("One."));
    rig.push(turn(TurnEnd::Done));
    rig.tick();
    assert_eq!(rig.told(), [answer("One.", true)]);
    // The first answer is not told again for the second.
    rig.tick();
    assert!(rig.told().is_empty());
    rig.push(user(&first));
    rig.push(agent("Two."));
    rig.push(turn(TurnEnd::Done));
    rig.tick();
    assert_eq!(rig.told(), [answer("Two.", false)]);
}

#[test]
fn a_refused_prompt_takes_only_itself_off() {
    let mut rig = rig();
    let sent = |number| Sent {
        number,
        text: "Go".to_owned(),
        after: None,
        seen: None,
        at: Instant::now(),
    };
    let talk = |chat: &str, sent| Talk {
        channel: "test".to_owned(),
        chat: chat.to_owned(),
        waits: Vec::new(),
        sent,
        asked: Vec::new(),
    };
    let channels = &mut rig.chats.channels;
    channels.talks = vec![
        talk("old", vec![sent(1)]),
        talk("new", vec![sent(2), sent(3)]),
    ];
    let refused = |prompt| Refused {
        channel: "test".to_owned(),
        prompt,
        why: "No.".to_owned(),
    };
    let left = |channels: &Channels| {
        let sent = channels.talks.iter().flat_map(|talk| &talk.sent);
        sent.map(|sent| sent.number).collect::<Vec<_>>()
    };
    channels.refused(refused(Some(2)));
    assert_eq!(left(channels), [1, 3]);
    // A stop has none, and one told of before is not told again.
    channels.refused(refused(None));
    channels.refused(refused(Some(2)));
    assert_eq!(left(channels), [1, 3]);
    channels.refused(refused(Some(3)));
    channels.refused(refused(Some(1)));
    let more = |more| Told::Problem {
        why: "No.".to_owned(),
        more,
    };
    // More is to come while any of its chats has an answer to give.
    assert_eq!(rig.told(), [
        more(true),
        more(true),
        more(true),
        more(false)
    ]);
}

#[test]
fn an_answer_says_that_another_chat_still_works() {
    let mut rig = rig();
    rig.ask("Go on");
    let text = framed(rig.command());
    rig.push(user(&text));
    rig.push(agent("One."));
    rig.push(turn(TurnEnd::Done));
    let mut talk = rig.chats.channels.talks.remove(0);
    rig.chats.follow(&mut talk, true, Instant::now());
    let text = "One.".to_owned();
    assert_eq!(rig.told(), [Told::Answer { text, more: true }]);
}

#[test]
fn the_answer_of_a_turn_that_let_its_prompt_go_is_told() {
    let mut rig = rig();
    rig.ask("Do all of it");
    let text = framed(rig.command());
    rig.push(user(&text));
    rig.push(agent("I start."));
    rig.transcript(|transcript| transcript.status = Status::Working);
    rig.tick();
    // The chat keeps only its end, long after the prompt was sent.
    rig.transcript(|transcript| {
        transcript.entries.clear();
        transcript.entries.push(Entry {
            id: EntryId(5000),
            kind: agent("All done."),
        });
        transcript.truncated = true;
    });
    rig.chats.channels.talks[0].sent[0].at -= SHOWS;
    rig.tick();
    assert!(rig.told().is_empty());
    rig.push(turn(TurnEnd::Done));
    rig.transcript(|transcript| transcript.status = Status::Idle);
    rig.tick();
    let text = "All done.".to_owned();
    assert_eq!(rig.told(), [Told::Answer { text, more: false }]);
}

#[test]
fn nothing_is_asked_of_the_chats_before_the_agents_are_known() {
    let mut rig = rig();
    let look = lock(&rig.chats.state).setup.look();
    rig.ask("Hello");
    assert!(rig.chats.channels.talks.is_empty() && rig.told().is_empty());
    lock(&rig.chats.state).setup.looked(look, None, Vec::new());
    // A later look holds nothing up.
    lock(&rig.chats.state).setup.look();
    rig.tick();
    assert!(framed(rig.command()).ends_with("Hello"));
}

#[test]
fn a_chat_that_never_started_is_left_for_one_with_another_agent() {
    let mut rig = rig();
    let fail = |rig: &Rig| {
        let mut state = lock(&rig.chats.state);
        state.chats[0].agent = "claude".to_owned();
        state.chats[0].session = None;
        state.chats[0].phase = Phase::Failed("not installed".to_owned());
    };
    let why = |rig: &Rig| match &rig.told()[..] {
        [Told::Problem { why, .. }] => why.clone(),
        told => panic!("{told:?}"),
    };
    // With the same agent it is tried again, and no other is listed.
    fail(&rig);
    starts_with(&rig, "claude");
    rig.ask("Hello");
    assert!(why(&rig).starts_with("The chat did not start"));
    // This one starts a new chat, which the test has no folder for.
    fail(&rig);
    starts_with(&rig, "codex");
    rig.ask("Hello");
    assert!(!why(&rig).starts_with("The chat did not start"));
}

#[test]
fn stopping_reaches_a_prompt_just_sent_and_a_chat_before_a_new_one() {
    let mut rig = rig();
    rig.ask("Go on");
    let _ = rig.command();
    // The chat does not say yet that it works, and `/new` was sent since.
    let place = Place {
        thread: 2,
        chat: None,
    };
    assert!(rig.hub.ask("test", Ask::Stop { place }));
    rig.tick();
    assert!(matches!(rig.command(), Command::Cancel));
    assert!(rig.told().is_empty());
}

#[test]
fn a_chat_that_left_memory_is_gone_on_with() {
    let mut rig = rig();
    rig.chats.store = Some(rig._dir.path().join("chats.json"));
    let host = rig.host.clone();
    rig.chats.keep = Some(1);
    rig.chats.open_history(&host, &json!({})).unwrap();
    {
        let mut state = lock(&rig.chats.state);
        state.keep_records();
        state.chats.clear();
        // Others that run take all the room there is.
        for id in ["c2", "c3"] {
            let [id, owner, agent, cwd] = [id, OWNER, "claude", "/w"].map(str::to_owned);
            state.chats.push(Chat::starting(id, owner, agent, cwd));
        }
    }
    let until_loaded = |rig: &mut Rig| {
        for _ in 0..500 {
            if !lock(&rig.chats.state).history.loaded.is_empty() {
                return rig.tick();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it was not looked for");
    };
    rig.ask("Where were we?");
    assert!(rig.told().is_empty() && rig.chats.channels.more("test"));
    until_loaded(&mut rig);
    assert_eq!(lock(&rig.chats.state).chats[0].id, "c1");
    assert!(rig.chats.channels.held.is_empty());
    // It was started again: this computer has no program for it.
    assert!(
        matches!(&rig.told()[..], [Told::Problem { why, .. }] if why.contains("not installed"))
    );

    // It is found, but who asked left meanwhile, or stopped it.
    let until_found = |rig: &Rig| {
        for _ in 0..500 {
            if !lock(&rig.chats.state).history.loaded.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it was not looked for");
    };
    for ask in [Ask::Leave, Ask::Stop { place: c1() }] {
        lock(&rig.chats.state).chats.retain(|chat| chat.id != "c1");
        rig.ask("Delete the branch");
        until_found(&rig);
        let stops = matches!(ask, Ask::Stop { .. });
        assert!(rig.hub.ask("test", ask));
        rig.tick();
        let why = "Stopped.".to_owned();
        let told = stops.then_some(Told::Problem { why, more: false });
        assert_eq!(rig.told(), told.into_iter().collect::<Vec<_>>());
        assert!(rig.chats.channels.held.is_empty() && rig.chats.channels.talks.is_empty());
        // Nor was it started again for that.
        let state = lock(&rig.chats.state);
        let chat = state.chats.iter().find(|chat| chat.id == "c1").unwrap();
        assert!(matches!(chat.phase, Phase::Ended(_)));
    }
    // What is written as it is found comes after what waited for it.
    lock(&rig.chats.state).chats.retain(|chat| chat.id != "c1");
    rig.ask("First");
    until_found(&rig);
    let second = "Second".to_owned();
    (rig.chats)
        .channel_prompt(&host, "test", c1(), second, true)
        .unwrap();
    let held = &rig.chats.channels.held;
    let waits: Vec<&str> = held.iter().map(|held| &*held.text).collect();
    assert_eq!(waits, ["First", "Second"]);
    rig.tick();
    assert!(rig.chats.channels.held.is_empty());
    // Both went to that chat, which can't start here: that is told once.
    let told = rig.told();
    assert!(
        matches!(&told[..], [Told::Problem { why, more: false }] if why.contains("did not start")),
        "{told:?}"
    );
    assert!(rig.chats.channels.talks.is_empty());

    // One that is nowhere is not waited for, and `/stop` drops what waits.
    let gone = || Place {
        thread: 1,
        chat: Some("gone".to_owned()),
    };
    let text = "Hello".to_owned();
    assert!(rig.hub.ask("test", Ask::Prompt {
        place: gone(),
        text: text.clone(),
    }));
    assert!(rig.hub.ask("test", Ask::Stop { place: gone() }));
    rig.tick();
    let why = "Stopped.".to_owned();
    assert_eq!(rig.told(), [Told::Problem { why, more: false }]);
    until_loaded(&mut rig);
    assert!(rig.told().is_empty());
    assert!(rig.hub.ask("test", Ask::Prompt {
        place: gone(),
        text,
    }));
    rig.tick();
    until_loaded(&mut rig);
    assert!(rig.chats.channels.held.is_empty());
    assert!(matches!(&rig.told()[..], [Told::Problem { .. }]));

    // One that can't be read is not gone: no new chat takes its place.
    lock(&rig.chats.state).chats.retain(|chat| chat.id != "c1");
    let db = rusqlite::Connection::open(rig._dir.path().join("chats.sqlite")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute_batch("ALTER TABLE pinned RENAME TO away")
        .unwrap();
    rig.ask("And now?");
    until_loaded(&mut rig);
    let why = UNREAD.to_owned();
    assert_eq!(rig.told(), [Told::Problem { why, more: false }]);
    assert!(rig.chats.channels.held.is_empty());
    assert_eq!(lock(&rig.chats.state).chats.len(), 2);
}
