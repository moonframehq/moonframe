use {
    super::*,
    crate::commands::{MAX_CONTEXT, command},
    herdr_chat_protocol::{Change, Entry, EntryId, EntryKind},
    moonframe_providers::Event,
    std::path::Path,
};

// keep-sorted start
mod opened;
mod prompt_to_app;
mod senders;
#[path = "../../moonframe-core/tests/support/simple_manifest.rs"]
mod simple_manifest;
// keep-sorted end

pub(super) fn simple_packages(root: &Path) -> Vec<PathBuf> {
    simple_manifest::packages(root, None).unwrap()
}

pub(crate) type Seen = Arc<Mutex<Vec<Event>>>;

pub(crate) fn host(settings: &str, dir: &Path) -> (Handle, Seen) {
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let events: moonframe_providers::Events = {
        let seen = Arc::clone(&seen);
        Arc::new(move |event| seen.lock().unwrap().push(event))
    };
    let settings =
        moonframe_providers::from_json(&serde_json::from_str(settings).unwrap()).unwrap();
    (Handle::new("chat", dir, settings, events), seen)
}

pub(crate) fn message(text: &str) -> Data {
    moonframe_providers::from_json(&serde_json::from_str(text).unwrap()).unwrap()
}

pub(crate) fn replies(seen: &Seen) -> Vec<Value> {
    seen.lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            Event::Sent { msg, .. } => Some(to_json(msg)),
            _ => None,
        })
        .collect()
}

pub(crate) fn published(seen: &Seen) -> Value {
    let seen = seen.lock().unwrap();
    seen.iter()
        .rev()
        .find_map(|event| match event {
            Event::Published { data, .. } => Some(to_json(data)),
            _ => None,
        })
        .unwrap()
}

pub(crate) fn chats(dir: &Path, settings: &str) -> (Chats, Handle, Seen) {
    let store = dir.join("chats.json");
    // As a JSON string, so a Windows path's backslashes are escaped.
    let store = serde_json::to_string(&store.display().to_string()).unwrap();
    let settings = settings.replace("\"STORE\"", &store);
    let (host, seen) = host(&settings, dir);
    // Only the program the settings name: never one installed here.
    let mut chats = Chats::default();
    chats.isolated = true;
    chats.start(&host).unwrap();
    (chats, host, seen)
}

#[test]
fn an_app_may_keep_more_chats_than_the_default() {
    for (keep, kept) in [("", 24), (r#""keep": 30,"#, 30)] {
        let dir = tempfile::tempdir().unwrap();
        let (mut chats, host, seen) = chats(
            dir.path(),
            &format!(
                r#"{{ {keep} "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }}"#
            ),
        );
        // Without the program each fails at once, so may be dropped.
        for _ in 0..32 {
            chats.receive(&host, "chat", message(r#"{ "start": "claude" }"#));
        }
        assert_eq!(published(&seen)["chats"].as_array().unwrap().len(), kept);
    }
}

#[test]
fn a_favorite_is_kept_however_old_and_across_launches() {
    let dir = tempfile::tempdir().unwrap();
    let settings =
        r#"{ "keep": 2, "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#;
    let (mut first, host, seen) = chats(dir.path(), settings);
    first.receive(&host, "chat", message(r#"{ "start": "claude" }"#));
    let id = replies(&seen)[0]["chat"].as_str().unwrap().to_owned();
    let favorite = |rest: &str| message(&format!(r#"{{ "favorite": "{id}"{rest}, "id": "fav" }}"#));
    // Another mod's is not its to mark, and it says which way.
    first.receive(&host, "other", favorite(r#", "on": true"#));
    first.receive(&host, "chat", favorite(""));
    assert_eq!(published(&seen)["chats"][0]["favorite"], false);
    first.receive(&host, "chat", favorite(r#", "on": true"#));
    assert_eq!(published(&seen)["chats"][0]["favorite"], true);
    for _ in 0..5 {
        first.receive(&host, "chat", message(r#"{ "start": "claude" }"#));
    }
    let kept = |seen: &Seen| {
        let chats = published(seen)["chats"].as_array().unwrap().clone();
        (chats.len(), chats.iter().any(|chat| chat["id"] == id))
    };
    // Beside the two others there is room for.
    assert_eq!(kept(&seen), (3, true));
    let (mut second, host, seen) = chats(dir.path(), settings);
    assert_eq!(kept(&seen), (3, true));
    second.receive(&host, "chat", favorite(r#", "on": false"#));
    for _ in 0..2 {
        second.receive(&host, "chat", message(r#"{ "start": "claude" }"#));
    }
    assert_eq!(kept(&seen), (2, false));
}

/// The count in an id starts again at each launch, and the clock may stand
/// still between two, or be set back.
#[test]
fn a_new_chat_never_takes_the_id_of_a_saved_one() {
    let dir = tempfile::tempdir().unwrap();
    let saved = ["1000-1", "1000-2"].map(
        |id| json!({ "id": id, "owner": "chat", "agent": "claude", "cwd": "/", "favorite": true }),
    );
    std::fs::write(
        dir.path().join("chats.json"),
        json!({ "chats": saved }).to_string(),
    )
    .unwrap();
    let (mut chats, _host, _seen) = chats(
        dir.path(),
        r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#,
    );
    // The clock reads as it did when both were made.
    assert_eq!(chats.new_id(1000), "1000-3");
    assert_eq!(chats.new_id(1000), "1000-4");
}

/// The next launch still tells the app's MCP servers from an agent's own.
#[test]
fn the_servers_a_chat_was_given_are_saved() {
    let dir = tempfile::tempdir().unwrap();
    let saved = ["1000-1", "1000-2"]
        .map(|id| json!({ "id": id, "owner": "chat", "agent": "claude", "cwd": "/" }));
    let [mut with, older] = saved;
    with["given"] = json!(["plugin-brain"]);
    with["sheprds"] = true.into();
    // Where it was before its agent ran, wherever that leads now.
    with["folder"] = json!("/work");
    let store = dir.path().join("chats.json");
    std::fs::write(&store, json!({ "chats": [with, older] }).to_string()).unwrap();
    let settings = r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#;
    for _ in 0..2 {
        let (chats, _host, _seen) = chats(dir.path(), settings);
        let state = lock(&chats.state);
        assert_eq!(state.chat("1000-1").unwrap().given, ["plugin-brain"]);
        assert!(state.chat("1000-2").unwrap().given.is_empty());
        assert!(state.chat("1000-1").unwrap().sheprds && !state.chat("1000-2").unwrap().sheprds);
        let folder = |id| state.chat(id).unwrap().folder.clone();
        assert_eq!(
            (folder("1000-1"), folder("1000-2")),
            (Some("/work".into()), None)
        );
        chats.save(&state);
    }
}

/// A chat ended while the app was closed resumes as its own mod shows it.
#[test]
fn a_chat_asleep_wakes_as_its_mod_shows_it() {
    let asleep = || Phase::Ended(wake::ASLEEP.to_owned());
    let stopped = || Phase::Ended("stopped".to_owned());
    for (left, wakes, from, session, asked, status) in [
        (Phase::Live, true, "chat", true, true, "failed"),
        // Not opened at the launch that found it so, it is at a later one.
        (asleep(), true, "chat", true, true, "failed"),
        // Ended while the app ran, it waits for Resume.
        (stopped(), true, "chat", true, true, "ended"),
        (
            Phase::Failed(String::new()),
            true,
            "chat",
            true,
            true,
            "ended",
        ),
        (Phase::Live, true, "chat", true, false, "ended"),
        (Phase::Live, true, "other", true, true, "ended"),
        (Phase::Live, true, "chat", false, true, "ended"),
        (Phase::Live, false, "chat", true, true, "ended"),
    ] {
        let case = format!("{left:?} {wakes} {from} {session} {asked}");
        let dir = tempfile::tempdir().unwrap();
        let settings = format!(
            r#"{{ "wakes": {wakes}, "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }}"#
        );
        let (mut first, host, seen) = chats(dir.path(), &settings);
        first.receive(&host, "chat", message(r#"{ "start": "claude" }"#));
        let id = replies(&seen)[0]["chat"].as_str().unwrap().to_owned();
        {
            let mut state = lock(&first.state);
            state.chats[0].session = session.then(|| "session-1".to_owned());
            state.chats[0].phase = left;
            state.unsaved = true;
        }
        first.publish(&host);
        let (mut second, host, seen) = chats(dir.path(), &settings);
        // A program that can't run: waking shows as the start that fails.
        second.program = Some("/nowhere/herdr-acp".into());
        second.receive(
            &host,
            from,
            message(&format!(r#"{{ "focus": "{id}", "wake": {asked} }}"#)),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            second.tick(&host);
            let shown = published(&seen)["chats"][0]["status"].clone();
            if shown != "starting" || std::time::Instant::now() > deadline {
                assert_eq!(shown, status, "{case}");
                break;
            }
            thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

#[test]
fn a_bad_agent_name_or_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) =
        chats(dir.path(), r#"{ "starters": ["chat"], "store": "STORE" }"#);
    chats.receive(&host, "chat", message(r#"{ "start": "../evil" }"#));
    chats.receive(
        &host,
        "chat",
        message(r#"{ "start": "claude", "cwd": "/no/such/folder" }"#),
    );
    let answers = replies(&seen);
    assert_eq!(answers[0]["ok"], false);
    assert_eq!(answers[1]["ok"], false);
}

#[test]
fn chats_are_saved_and_one_that_ended_comes_back_resumable() {
    let dir = tempfile::tempdir().unwrap();
    let settings = r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#;
    let (mut first, host, _) = chats(dir.path(), settings);
    first.receive(&host, "chat", message(r#"{ "start": "codex" }"#));
    {
        let mut state = lock(&first.state);
        state.chats[0].session = Some("session-1".to_owned());
        state.unsaved = true;
    }
    first.publish(&host);
    let (_second, _, seen) = chats(dir.path(), settings);
    let chat = &published(&seen)["chats"][0];
    assert_eq!(chat["agent"], "codex");
    assert_eq!(chat["status"], "ended");
    assert_eq!(chat["session"], "session-1");
}

#[test]
fn the_chat_in_view_shares_more_of_its_transcript() {
    let mut transcript = Transcript::new("claude");
    for at in 0..20 {
        let entry = Entry {
            id: EntryId(at),
            kind: EntryKind::Agent {
                text: "x".repeat(300 * 1024),
            },
        };
        transcript.apply(&Change::Push { entry }).unwrap();
    }
    let short = project::transcript(&transcript, project::SHORT_ENTRIES);
    assert_eq!(
        short["entries"].as_array().unwrap().len(),
        project::SHORT_ENTRIES
    );
    assert_eq!(short["hidden"], 20 - project::SHORT_ENTRIES);
    let text = short["entries"][0]["kind"]["text"].as_str().unwrap();
    assert!(text.len() <= 256 * 1024 + 3 && text.starts_with('…'));
    let full = project::transcript(&transcript, project::FULL_ENTRIES);
    assert_eq!(full["entries"].as_array().unwrap().len(), 20);
}

#[test]
fn chats_shown_in_two_windows_both_keep_what_their_menus_offer() {
    let dir = tempfile::tempdir().unwrap();
    let settings = r#"{ "starters": ["chat"], "program": "/nowhere/herdr-acp" }"#;
    let (mut chats, host, seen) = chats(dir.path(), settings);
    for _ in 0..3 {
        chats.receive(&host, "chat", message(r#"{ "start": "claude" }"#));
    }
    let ids: Vec<String> = {
        let mut state = lock(&chats.state);
        state.shown = shown::Shown::default();
        for chat in &mut state.chats {
            let mut transcript = Transcript::new("Claude");
            transcript.modes = serde_json::from_value(json!({
                "current": "default",
                "available": [{ "id": "default", "name": "Ask First" }],
            }))
            .unwrap();
            chat.transcript = Some(transcript);
        }
        state.chats.iter().map(|chat| chat.id.clone()).collect()
    };
    for id in &ids[..2] {
        let focus = json!({ "focus": id }).to_string();
        chats.receive(&host, "chat/agent-chat#main", message(&focus));
    }
    let offered = |id: &str| {
        let shared = published(&seen);
        let all = shared["chats"].as_array().unwrap();
        let chat = all.iter().find(|chat| chat["id"] == id).unwrap();
        chat["view"]["mode"]["choices"].is_array()
    };
    assert!(offered(&ids[0]) && offered(&ids[1]));
    assert!(!offered(&ids[2]), "one no view shows is short");
}

/// Against the installed herdr-acp and Claude: starts a chat, attaches,
/// toggles auto-accept (answered by herdr-acp itself, so no tokens are
/// spent) and closes it. `cargo test -p moonframe-chat -- --ignored`.
#[test]
#[ignore = "needs herdr-acp and claude installed"]
fn a_real_chat_starts_attaches_and_takes_commands() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let store = serde_json::to_string(&dir.path().join("chats.json")).unwrap();
    let (host, seen) = host(
        &format!(r#"{{ "starters": ["chat"], "store": {store} }}"#),
        dir.path(),
    );
    let mut chats = Chats::default();
    chats.start(&host).unwrap();
    assert!(chats.program.is_some(), "herdr-acp not found");
    chats.receive(
        &host,
        "chat",
        message(&format!(
            r#"{{ "start": "claude", "cwd": {} }}"#,
            json!(cwd.path())
        )),
    );
    let id = replies(&seen)[0]["chat"].as_str().unwrap().to_owned();
    // Sent while it starts: held, and sent as it attaches.
    chats.receive(
        &host,
        "chat",
        message(&format!(
            r#"{{ "auto_accept": true, "chat": "{id}", "id": "aa" }}"#
        )),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        chats.tick(&host);
        let chat = published(&seen)["chats"][0].clone();
        if chat["status"] == "live" && chat["view"]["status"] != "starting" {
            break;
        }
        assert_ne!(chat["status"], "failed", "{chat}");
        assert!(
            std::time::Instant::now() < deadline,
            "never attached: {chat}"
        );
        thread::sleep(std::time::Duration::from_millis(200));
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        chats.tick(&host);
        if replies(&seen).iter().any(|reply| reply["reply"] == "aa") {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "no ack");
        thread::sleep(std::time::Duration::from_millis(50));
    }
    let ack = replies(&seen)
        .into_iter()
        .find(|reply| reply["reply"] == "aa")
        .unwrap();
    assert_eq!(ack["ok"], true, "{ack}");
    thread::sleep(std::time::Duration::from_millis(300));
    chats.tick(&host);
    assert_eq!(published(&seen)["chats"][0]["view"]["auto_accept"], true);
    eprintln!("model: {}", published(&seen)["chats"][0]["view"]["model"]);
    // A new chat lets the user switch to any other installed agent.
    let installed = published(&seen)["agents"].as_array().map_or(0, Vec::len);
    let offered = published(&seen)["chats"][0]["view"]["agents"].clone();
    eprintln!(
        "program: {}, agents: {offered}",
        published(&seen)["program"]
    );
    if installed > 1 {
        assert!(
            offered.as_array().is_some_and(|agents| agents.len() > 1),
            "{offered}"
        );
    }
    // Switching to Codex, when it is there, is acknowledged and recorded,
    // so a resume would start Codex.
    let codex = offered
        .as_array()
        .is_some_and(|agents| agents.iter().any(|agent| agent["id"] == "codex"));
    if codex {
        chats.receive(
            &host,
            "chat",
            message(&format!(
                r#"{{ "agent": "codex", "chat": "{id}", "id": "sw" }}"#
            )),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            chats.tick(&host);
            let switched = published(&seen)["chats"][0]["agent"] == "codex";
            let acked = replies(&seen).iter().any(|reply| reply["reply"] == "sw");
            if switched && acked {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no switch: {:?}",
                replies(&seen)
            );
            thread::sleep(std::time::Duration::from_millis(100));
        }
        let ack = replies(&seen)
            .into_iter()
            .find(|reply| reply["reply"] == "sw")
            .unwrap();
        assert_eq!(ack["ok"], true, "{ack}");
        eprintln!(
            "switched: {}",
            published(&seen)["chats"][0]["view"]["agent"]
        );
    }
    chats.receive(&host, "chat", message(&format!(r#"{{ "close": "{id}" }}"#)));
}

#[test]
fn a_program_setting_naming_no_file_falls_back_to_the_search() {
    let dir = tempfile::tempdir().unwrap();
    let installed = dir.path().join("Sheprd.app/herdr-acp");
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    std::fs::write(&installed, "").unwrap();
    let bundled = [dir.path().join("Herdr.app/herdr-acp"), installed.clone()];
    let missing = Path::new("/nowhere/herdr-acp");
    let found = program::find(Some(missing), &[], std::ffi::OsStr::new(""), &bundled);
    assert_eq!(found.program.as_deref(), Some(installed.as_path()));
    assert_eq!(found.missing.as_deref(), Some(missing));
    // A setting naming a file wins, and nothing is missing.
    let found = program::find(Some(&installed), &[], std::ffi::OsStr::new(""), &[]);
    assert_eq!(found, program::Found {
        program: Some(installed.clone()),
        missing: None
    });
    // The one an app ships beside its executable comes before any other.
    let own = dir.path().join("Simple.app/Contents/MacOS");
    std::fs::create_dir_all(&own).unwrap();
    let shipped = program::shipped(Some(&own.join("moonframe")));
    assert_eq!(found_none(&shipped, &bundled), Some(installed.clone()));
    let beside = own.join(format!("sheprd-acp{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&beside, "").unwrap();
    assert_eq!(found_none(&shipped, &bundled), Some(beside));
    // On Linux, among the app's files, before one another app put in `bin`.
    let prefix = dir.path().join("prefix");
    let program = format!("sheprd-acp{}", std::env::consts::EXE_SUFFIX);
    let files = prefix.join("share/moonframe-simple");
    for folder in [&prefix.join("bin"), &files] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join(&program), "").unwrap();
    }
    let shipped = program::shipped(Some(&prefix.join("bin/moonframe-simple")));
    assert_eq!(found_none(&shipped, &bundled), Some(files.join(program)));
    // An app's newest name for the program comes before its old one.
    let bundled = program::bundled(Some(Path::new("/Users/me")));
    let at = |name: &str| {
        bundled
            .iter()
            .position(|path| path == Path::new(name))
            .unwrap()
    };
    assert!(
        at("/Users/me/Applications/Sheprd.app/Contents/MacOS/sheprd-acp")
            < at("/Users/me/Applications/Sheprd.app/Contents/MacOS/herdr-acp")
    );
    // The provider says the setting was passed over.
    let (_chats, _host, seen) = chats(
        dir.path(),
        r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#,
    );
    let shared = published(&seen);
    assert!(
        shared["warning"]
            .as_str()
            .unwrap()
            .contains("/nowhere/herdr-acp")
    );
}

/// The program found with no setting and nothing on the search path.
fn found_none(shipped: &[PathBuf], bundled: &[PathBuf]) -> Option<PathBuf> {
    program::find(None, shipped, std::ffi::OsStr::new(""), bundled).program
}

#[test]
fn a_prompt_carries_its_context_in_a_frame_the_view_hides() {
    let framed = command(
        "prompt",
        &json!({ "prompt": "Summarize" }),
        Some("Mail: Re: invoice"),
    )
    .unwrap();
    let Command::Prompt { text, .. } = framed else {
        panic!()
    };
    assert_eq!(
        moonframe_chat_view::unframe(&text),
        (Some("Mail: Re: invoice"), "Summarize")
    );
    // A start's context waits for the first prompt; a prompt's own wins.
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = chats(
        dir.path(),
        r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#,
    );
    chats.receive(
        &host,
        "chat",
        message(r#"{ "start": "claude", "context": "You help with mail." }"#),
    );
    let id = replies(&seen)[0]["chat"].as_str().unwrap().to_owned();
    assert_eq!(
        chats.start_context("chat", &id).as_deref(),
        Some("You help with mail.")
    );
    assert_eq!(chats.start_context("other", &id), None, "not its chat");
    let too_long = "x".repeat(MAX_CONTEXT + 1);
    chats.receive(
        &host,
        "chat",
        message(&json!({ "start": "claude", "context": too_long, "id": "big" }).to_string()),
    );
    let refused = replies(&seen)
        .into_iter()
        .find(|reply| reply["reply"] == "big")
        .unwrap();
    assert_eq!(refused["ok"], false);
}

#[test]
fn chats_share_a_prepared_view_and_the_raw_transcript_only_on_request() {
    let dir = tempfile::tempdir().unwrap();
    for raw in [false, true] {
        let settings = format!(
            r#"{{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp", "raw": {raw} }}"#
        );
        let (mut chats, host, seen) = chats(dir.path(), &settings);
        chats.receive(&host, "chat", message(r#"{ "start": "claude" }"#));
        {
            let mut state = lock(&chats.state);
            let mut transcript = Transcript::new("Claude");
            for (at, kind) in [
                EntryKind::User {
                    text: moonframe_chat_view::frame("hidden", "Hello"),
                    files: 0,
                    note: None,
                    guest: None,
                },
                EntryKind::Agent {
                    text: "Hi there".to_owned(),
                },
            ]
            .into_iter()
            .enumerate()
            {
                let entry = Entry {
                    id: EntryId(at as u64),
                    kind,
                };
                transcript.apply(&Change::Push { entry }).unwrap();
            }
            state.chats[0].transcript = Some(transcript);
            state.dirty = true;
        }
        chats.publish(&host);
        // Without the setting, only an installed package gets a list.
        assert_eq!(published(&seen).get("list_only_mods"), None);
        let chat = &published(&seen)["chats"][0];
        let rows = chat["view"]["rows"].as_array().unwrap();
        assert_eq!(rows[0]["type"], "user");
        assert_eq!(rows[0]["text"], "Hello");
        assert_eq!(rows[0]["context"], true);
        assert_eq!(rows[1]["text"], "Hi there");
        assert_eq!(chat.get("transcript").is_some(), raw);
        drop(chats);
        let _ = std::fs::remove_file(dir.path().join("chats.json"));
    }
}

#[test]
fn commands_wait_for_a_starting_chat_and_answer_their_sender() {
    let dir = tempfile::tempdir().unwrap();
    let (chats, _host, _seen) = chats(
        dir.path(),
        r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#,
    );
    let starting = |id: &str, phase| Chat {
        created: 0,
        phase,
        ..Chat::starting(id.into(), "chat".into(), "claude".into(), "/".into())
    };
    {
        let mut state = lock(&chats.state);
        state.chats.push(starting("new", Phase::Starting));
        state
            .chats
            .push(starting("old", Phase::Ended("gone".to_owned())));
    }
    let prompt = || Command::Prompt {
        text: "hi".to_owned(),
        attachments: Vec::new(),
        origin: None,
    };
    let from = "chat/agent-chat#main";
    for _ in 0..hold::MAX_HELD {
        let sent = chats.command(from, "new", prompt(), json!("p"), "prompt");
        assert_eq!(sent, Ok(None), "answered as it attaches");
    }
    assert!(
        chats
            .command(from, "new", prompt(), json!("p"), "prompt")
            .is_err()
    );
    assert!(
        chats
            .command(from, "old", prompt(), json!("p"), "prompt")
            .is_err()
    );
    assert!(
        chats
            .command("other", "new", prompt(), json!("p"), "prompt")
            .is_err()
    );
    let state = lock(&chats.state);
    assert_eq!(state.chat("new").unwrap().held.len(), hold::MAX_HELD);
    assert!(state.pending.values().all(|pending| pending.to == from));
}

#[test]
fn the_start_context_goes_only_with_the_first_prompt_even_one_with_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = chats(
        dir.path(),
        r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#,
    );
    {
        let mut state = lock(&chats.state);
        state.chats.push(Chat {
            id: "new".to_owned(),
            owner: "chat".to_owned(),
            agent: "claude".to_owned(),
            cwd: "/".to_owned(),
            created: 0,
            pid: None,
            signing_birth: None,
            endpoint: None,
            session: None,
            phase: Phase::Starting,
            context: Some("You help with mail.".to_owned()),
            fresh: true,
            validation: None,
            settings: None,
            given: Vec::new(),
            sheprds: false,
            transcript: None,
            output_revisions: output::Revisions::default(),
            opened: subagents::Opened::default(),
            cursor: None,
            writer: None,
            held: Vec::new(),
            closing: false,
            favorite: false,
            folder: None,
            host: None,
            past: history::Past::default(),
            ran: Default::default(),
        });
    }
    // What the user pinned goes with it too, and with no later one. By
    // thread, as the other tests' chats have none.
    thread_local!(static PINNED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    PINNED.set(true);
    moonframe_providers::mcp::offer_words(|| PINNED.get().then(|| "No mushrooms.".to_owned()));
    for prompt in [
        r#"{ "prompt": "hi", "chat": "new", "context": "Its own" }"#,
        r#"{ "prompt": "again", "chat": "new" }"#,
    ] {
        chats.receive(&host, "chat", message(prompt));
    }
    assert!(replies(&seen).is_empty(), "held, answered as it attaches");
    assert_eq!(chats.start_context("chat", "new"), None);
    let state = lock(&chats.state);
    let held = |index: usize| match &state.chat("new").unwrap().held[index].1 {
        Command::Prompt { text, .. } => moonframe_chat_view::unframe(text),
        _ => panic!("not a prompt"),
    };
    assert_eq!(held(0), (Some("Its own\n\nNo mushrooms."), "hi"));
    assert_eq!(held(1), (None, "again"));
}

#[test]
fn tool_output_caches_pages_and_refreshes_on_replace() {
    use herdr_chat_protocol::{Tool, ToolContent, ToolKind, ToolStatus};

    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = chats(
        dir.path(),
        r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#,
    );
    chats.receive(&host, "chat", message(r#"{ "start": "claude" }"#));
    let id = replies(&seen)[0]["chat"].as_str().unwrap().to_owned();
    let first_page = "a".repeat(4096);
    let tool_entry = |text: String| Entry {
        id: EntryId(2),
        kind: EntryKind::Tool(Tool {
            call_id: "call-1".to_owned(),
            content: vec![ToolContent::Text { text }],
            kind: ToolKind::Execute,
            locations: Vec::new(),
            parent: None,
            started_ms: None,
            status: ToolStatus::Completed,
            title: "run".to_owned(),
        }),
    };
    {
        let mut state = lock(&chats.state);
        let mut transcript = Transcript::new("Claude");
        transcript
            .apply(&Change::Push {
                entry: tool_entry(format!("{first_page}tail")),
            })
            .unwrap();
        let chat = state.chat_mut(&id).unwrap();
        chat.transcript = Some(transcript);
        chat.output_revisions.on_snapshot();
    }

    // First page populates the cache; second page hits the same cached index.
    chats.receive(
        &host,
        "chat",
        message(&format!(
            r#"{{ "tool_output": "e2", "chat": "{id}", "page": 0, "id": "p0" }}"#
        )),
    );
    assert!(chats.output_cache.is_some());
    chats.receive(
        &host,
        "chat",
        message(&format!(
            r#"{{ "tool_output": "e2", "chat": "{id}", "page": 1, "id": "p1" }}"#
        )),
    );
    // An unrelated entry change leaves the cached tool output intact.
    {
        let mut state = lock(&chats.state);
        let chat = state.chat_mut(&id).unwrap();
        let push = Change::Push {
            entry: Entry {
                id: EntryId(3),
                kind: EntryKind::Agent {
                    text: "done".to_owned(),
                },
            },
        };
        chat.transcript.as_mut().unwrap().apply(&push).unwrap();
        chat.output_revisions.on_change(&push);
        assert!(matches!(
            output::lookup(chat, "e2", chats.output_cache.as_ref()),
            Ok(output::Lookup::Cached)
        ));
    }
    // Replacing e2 invalidates the cache and serves the updated text.
    {
        let mut state = lock(&chats.state);
        let chat = state.chat_mut(&id).unwrap();
        let replace = Change::Replace {
            entry: tool_entry("updated".to_owned()),
        };
        chat.transcript.as_mut().unwrap().apply(&replace).unwrap();
        chat.output_revisions.on_change(&replace);
    }
    chats.receive(
        &host,
        "chat",
        message(&format!(
            r#"{{ "tool_output": "e2", "chat": "{id}", "page": 0, "id": "p2" }}"#
        )),
    );

    let answers = replies(&seen);
    let reply = |tag: &str| answers.iter().find(|r| r["reply"] == tag).unwrap();
    assert_eq!(reply("p0")["text"], first_page);
    assert_eq!(reply("p0")["more"], true);
    assert_eq!(reply("p1")["text"], "tail");
    assert_eq!(reply("p1")["more"], false);
    assert_eq!(reply("p2")["text"], "updated");
    assert_eq!(reply("p2")["more"], false);

    // Closing the chat clears its cached output.
    chats.receive(&host, "chat", message(&format!(r#"{{ "close": "{id}" }}"#)));
    assert!(chats.output_cache.is_none());
}

#[cfg(feature = "chat-recording")]
#[test]
#[ignore = "needs sheprd-acp built with integration-test on PATH"]
fn recording_honors_fixture_name_and_leaves_saved_chats_alone() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("chats.json");
    let saved = r#"{"chats":[{"id":"old","owner":"chat","agent":"codex","cwd":"/"}]}"#;
    std::fs::write(&store, saved).unwrap();
    let file = dir.path().join("sample.json");
    let mut fixture =
        json!({"name":"Studio 🌙", "tokens_per_second":0, "replies":{"Hello":"Hello!"}});
    std::fs::write(&file, fixture.to_string()).unwrap();
    let settings = json!({"starters":["chat"], "fixture":"sample.json", "store":store});
    let (host, seen) = host(&settings.to_string(), dir.path());
    let mut chats = Chats::default();
    chats.start(&host).unwrap();
    assert!(
        published(&seen)["warning"]
            .as_str()
            .unwrap()
            .contains("tokens_per_second")
    );
    chats.receive(&host, "chat", message(r#"{ "start": "Mockup" }"#));
    assert_eq!(replies(&seen)[0]["ok"], false);
    drop(chats);
    let (host, seen) = self::host(&settings.to_string(), dir.path());
    let mut chats = Chats::default();
    fixture["tokens_per_second"] = json!(240);
    std::fs::write(file, fixture.to_string()).unwrap();
    chats.start(&host).unwrap();
    assert_eq!(published(&seen)["default"], "claude");
    assert_eq!(published(&seen)["chats"][0]["id"], "old");
    chats.receive(&host, "chat", message(r#"{ "start": "Mockup" }"#));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(25);
    loop {
        chats.tick(&host);
        let chat = &published(&seen)["chats"][0];
        if chat["view"]["status"] == "idle" {
            assert_eq!(chat["view"]["agent"], "Studio 🌙");
            break;
        }
        assert!(
            chat["status"] != "failed" && std::time::Instant::now() < deadline,
            "{chat}"
        );
        thread::sleep(std::time::Duration::from_millis(20));
    }
    let id = replies(&seen)[0]["chat"].clone();
    let prompt = json!({"chat":id,"prompt":"Hello","context":"The app adds this frame."});
    chats.receive(
        &host,
        "chat",
        moonframe_providers::from_json(&prompt).unwrap(),
    );
    loop {
        chats.tick(&host);
        let view = &published(&seen)["chats"][0]["view"];
        if view["status"] == "idle"
            && view["rows"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["text"] == "Hello!")
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{view}");
        thread::sleep(std::time::Duration::from_millis(20));
    }
    // Exercise quitting both an attached recording and one still launching.
    chats.receive(&host, "chat", message(r#"{ "start": "Mockup" }"#));
    drop(chats);
    assert_eq!(std::fs::read_to_string(store).unwrap(), saved);
}

#[cfg(all(unix, feature = "chat-recording"))]
#[test]
fn fixture_and_real_agents_share_the_picker_and_real_launch_uses_its_own_arguments() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("chat-peer");
    std::fs::write(
        &program,
        r#"#!/bin/sh
case "$1" in
    agents) echo codex ;;
    mockup-serve) exit 0 ;;
    *) printf '%s\n' "$@" >launch-arguments; exit 1 ;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.path().join("fixture.json"), "{}").unwrap();
    let settings = json!({"starters":["chat"], "fixture":"fixture.json", "program":program,
        "cwd":dir.path(), "store":dir.path().join("store.json"), "agent":"codex"});
    let (host, seen) = host(&settings.to_string(), dir.path());
    let mut chats = Chats::default();
    chats.start(&host).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while published(&seen)["agents"] != json!(["codex", "Mockup"]) {
        assert!(std::time::Instant::now() < deadline, "agent picker");
        thread::sleep(std::time::Duration::from_millis(10));
        chats.tick(&host);
    }
    chats.receive(&host, "chat", message(r#"{"start":"codex"}"#));
    while published(&seen)["chats"][0]["status"] != "failed" {
        assert!(
            std::time::Instant::now() < deadline,
            "test peer should exit"
        );
        thread::sleep(std::time::Duration::from_millis(10));
        chats.tick(&host);
    }
    assert_eq!(
        std::fs::read_to_string(dir.path().join("launch-arguments")).unwrap(),
        format!(
            "--headless\n--cwd\n{}\n--choose\ncodex\n",
            dir.path().display()
        )
    );
    let saved: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("store.json")).unwrap()).unwrap();
    assert_eq!(saved["chats"][0]["agent"], "codex");
}

#[test]
fn only_a_live_chat_working_keeps_its_clock_ticking() {
    let chat = |phase| {
        let mut transcript = Transcript::new("Claude");
        transcript.status = herdr_chat_protocol::Status::Working;
        Chat {
            id: "c".to_owned(),
            owner: "chat".to_owned(),
            agent: "claude".to_owned(),
            cwd: "/".to_owned(),
            created: 0,
            pid: None,
            signing_birth: None,
            endpoint: None,
            session: None,
            phase,
            context: None,
            fresh: false,
            validation: None,
            settings: None,
            given: Vec::new(),
            sheprds: false,
            transcript: Some(transcript),
            output_revisions: output::Revisions::default(),
            opened: subagents::Opened::default(),
            cursor: None,
            writer: None,
            held: Vec::new(),
            closing: false,
            favorite: false,
            folder: None,
            host: None,
            past: history::Past::default(),
            ran: Default::default(),
        }
    };
    assert!(project::ticking(&chat(Phase::Live)));
    // The program died mid-turn: its last transcript still says working.
    assert!(!project::ticking(&chat(Phase::Ended("gone".to_owned()))));
    assert!(!project::ticking(&chat(Phase::Failed("broke".to_owned()))));
    assert!(!project::ticking(&chat(Phase::Reconnecting)));
}

#[test]
fn files_may_be_sent_without_a_message() {
    let sent =
        |files: Value| command("prompt", &json!({ "prompt": "", "files": files }), None).is_ok();
    assert!(sent(json!(["/tmp/pasted-1.txt"])));
    assert!(!sent(json!([])));
}
