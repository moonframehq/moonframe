//! The provider against a chat program that is a process of its own, on every
//! system: this same executable, which stands in for `sheprd-acp`. It listens
//! where it is told, speaks the chat protocol, and has an "agent" under it.
//!
//! No test harness, as the program is started with `sheprd-acp`'s arguments.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    herdr_chat_protocol::{
        Change, ClientMessage, Command, Cursor, ENDPOINT_ENV, EndpointId, Entry, EntryId,
        EntryKind, ServerMessage, Status, Transcript, VERSION, endpoint_address, read_frame,
        write_frame,
    },
    moonframe_providers::{Event, Handle, Native, from_json, to_json},
    serde_json::{Value, json},
    sheprd_client::private_endpoint::{Connection, Listener},
    std::{
        path::Path,
        process::{Command as Program, Stdio},
        sync::{Arc, Mutex},
        thread,
        time::{Duration, Instant},
    },
};

#[cfg(unix)]
#[path = "peer/remote.rs"]
mod remote;
#[cfg(unix)]
#[path = "peer/schedules.rs"]
mod schedules;
#[cfg(unix)]
#[path = "peer/tools.rs"]
mod tools;

const FOLDER: &str = "MOONFRAME_PEER_TEST";
/// Set for the test of a chat on another computer.
const THERE: &str = "MOONFRAME_PEER_THERE";
/// The file that names where the agent listens, which is how it is known to run.
const AGENT: &str = "agent-endpoint";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        #[cfg(unix)]
        Some("mcp") if args[1] == "scheduler" => {
            moonframe_scheduler::run(args[2..].to_vec()).unwrap()
        },
        Some("--help") => println!("Options:\n  --headless\n  --mcp-server JSON"),
        Some("agents") => println!("claude"),
        Some("--headless") => serve(&args),
        #[cfg(unix)]
        Some("multiplex") => remote::multiplex(),
        Some("peer-agent") => agent(),
        // Asked for its tests by a runner, or run by it.
        Some("--list") => {},
        _ => match std::env::var_os(FOLDER) {
            #[cfg(unix)]
            Some(folder) if std::env::var_os(THERE).is_some() => {
                remote::a_chat_on_another_computer_outlives_what_happens_to_it(Path::new(&folder));
            },
            Some(folder) => a_chat_starts_answers_outlives_the_app_and_ends(Path::new(&folder)),
            None => {
                again(false);
                if cfg!(unix) {
                    again(true);
                }
            },
        },
    }
}

/// Runs the test with a state folder of its own, and as an app opened from
/// the desktop is on Windows: without a `HOME`.
fn again(there: bool) {
    let builder = tempfile::Builder::new();
    // Short, as a socket's path must be.
    let dir = if cfg!(unix) {
        builder.tempdir_in("/tmp")
    } else {
        builder.tempdir()
    }
    .unwrap();
    let folder = dir.path().canonicalize().unwrap();
    #[cfg(unix)]
    let mut test = Program::new(std::env::current_exe().unwrap());
    #[cfg(windows)]
    let mut test = {
        // Match the ZIP layout. No program setting and no Sheprd on PATH.
        let bundle = folder.join("Simple test");
        std::fs::create_dir(&bundle).unwrap();
        let executable = std::env::current_exe().unwrap();
        for name in ["Simple.exe", "sheprd-acp.exe"] {
            let file = bundle.join(name);
            if std::fs::hard_link(&executable, &file).is_err() {
                std::fs::copy(&executable, &file).unwrap();
            }
        }
        let mut test = Program::new(bundle.join("Simple.exe"));
        test.env("USERPROFILE", &folder)
            .env("APPDATA", folder.join("Roaming"))
            .env("PATH", folder.join("empty"));
        test
    };
    if there {
        test.env(THERE, "1");
    }
    let status = test
        .env(FOLDER, &folder)
        .env("XDG_STATE_HOME", &folder)
        .env_remove("MOONFRAME_SCHEDULER_BIN")
        .env_remove("HOME")
        .env_remove(ENDPOINT_ENV)
        .status()
        .unwrap();
    assert!(status.success());
    println!("peer: ok");
}

/// `sheprd-acp --headless`: one conversation, told whole to whoever connects.
fn serve(args: &[String]) {
    #[cfg(windows)]
    {
        assert_eq!(std::env::var_os("HOME"), std::env::var_os("USERPROFILE"));
        let npm = Path::new(&std::env::var_os("APPDATA").unwrap()).join("npm");
        assert!(std::env::split_paths(&std::env::var_os("PATH").unwrap()).any(|p| p == npm));
    }
    assert!(args.iter().any(|arg| arg == "claude"), "{args:?}");
    let endpoint: EndpointId = std::env::var(ENDPOINT_ENV).unwrap().parse().unwrap();
    let mut agent = Program::new(std::env::current_exe().unwrap())
        .arg("peer-agent")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    thread::spawn(move || agent.wait());
    let listener = Listener::bind(&endpoint_address(&endpoint).unwrap()).unwrap();
    let mut transcript = Transcript::new("Claude");
    transcript.status = Status::Idle;
    #[cfg(unix)]
    if std::env::var_os(THERE).is_none() {
        schedules::session(&mut transcript, args);
    } else {
        transcript.session = serde_json::from_value(json!({ "id": "there" })).unwrap();
    }
    let mut cursor = Cursor::new_epoch();
    loop {
        let (mut reader, mut writer, _closer) = listener.accept().unwrap().split().unwrap();
        while let Ok(Some(message)) = read_frame::<_, ClientMessage>(&mut reader) {
            let answers = match message {
                ClientMessage::Hello { .. } => vec![
                    ServerMessage::Welcome {
                        agent: "Claude".to_owned(),
                        pane: None,
                        version: VERSION,
                    },
                    ServerMessage::Snapshot {
                        cursor,
                        transcript: Box::new(transcript.clone()),
                    },
                ],
                ClientMessage::Command {
                    id,
                    command: Command::Prompt { text, .. },
                } => {
                    let next = transcript.entries.last().map_or(1, |last| last.id.0 + 1);
                    #[cfg(unix)]
                    let edit = remote::edit(&text, next + 2);
                    #[cfg(not(unix))]
                    let edit = Vec::new();
                    let heard = format!("heard {text}");
                    #[cfg(unix)]
                    let text_of = text.clone();
                    let said = [
                        EntryKind::User {
                            text,
                            files: 0,
                            note: None,
                            guest: None,
                        },
                        EntryKind::Agent { text: heard },
                    ];
                    let status = |status| Change::Status { status };
                    let mut changes = vec![status(Status::Working)];
                    for (kind, id) in said.into_iter().zip(next..) {
                        let id = EntryId(id);
                        changes.push(Change::Push {
                            entry: Entry { id, kind },
                        });
                    }
                    #[cfg(unix)]
                    let works = remote::reads(&text_of, args);
                    #[cfg(not(unix))]
                    let works = false;
                    if !works {
                        changes.push(status(Status::Idle));
                    }
                    changes.extend(edit);
                    let mut answers = Vec::new();
                    for change in changes {
                        cursor.seq += 1;
                        transcript.apply(&change).unwrap();
                        answers.push(ServerMessage::Change { change, cursor });
                    }
                    answers.push(ServerMessage::Ack { id, rejected: None });
                    answers
                },
                #[cfg(unix)]
                ClientMessage::Command {
                    id,
                    command: Command::Answer { option, .. },
                } => remote::allowed(&mut transcript, &mut cursor, id, &option),
                #[cfg(unix)]
                ClientMessage::Command {
                    id,
                    command:
                        Command::BoundPrompt {
                            endpoint: expected,
                            key,
                            idle_only,
                            by_hand: _,
                            text,
                        },
                } => {
                    assert_eq!(expected, endpoint);
                    assert_eq!(
                        Some(key),
                        herdr_chat_protocol::automation::chat_key(&endpoint, &transcript)
                    );
                    assert!(idle_only);
                    schedules::run(&mut transcript, &mut cursor, id, text)
                },
                _ => Vec::new(),
            };
            for answer in answers {
                if write_frame(&mut writer, &answer).is_err() {
                    break;
                }
            }
        }
    }
}

/// What the chat program starts, which has to end with it.
fn agent() {
    let endpoint = EndpointId::random();
    let listener = Listener::bind(&endpoint_address(&endpoint).unwrap()).unwrap();
    let folder = std::env::var_os(FOLDER).unwrap();
    let file = Path::new(&folder).join(AGENT);
    // Whole once it is there.
    let partial = file.with_extension("partial");
    std::fs::write(&partial, endpoint.as_str()).unwrap();
    std::fs::rename(partial, file).unwrap();
    loop {
        drop(listener.accept());
    }
}

/// Whether anything answers at `endpoint`.
fn answers(endpoint: &str) -> bool {
    let address = endpoint_address(&endpoint.parse().unwrap()).unwrap();
    Connection::connect(&address, Duration::from_millis(200)).is_ok()
}

struct App {
    chats: Box<dyn Native>,
    host: Handle,
    seen: Arc<Mutex<Vec<Event>>>,
}

impl App {
    fn open(folder: &Path) -> Self {
        let settings = json!({
            "scheduler":"schedules","starters": ["shell"],
            "program": cfg!(unix).then(|| std::env::current_exe().unwrap()),
            "cwd": if cfg!(unix){folder.join("mods/window-1")}else{folder.to_owned()}, "store": folder.join("chats.json"), "history": true,
        });
        Self::with(folder, &settings)
    }

    fn with(folder: &Path, settings: &Value) -> Self {
        let seen: Arc<Mutex<Vec<Event>>> = Arc::default();
        let events: moonframe_providers::Events = {
            let seen = Arc::clone(&seen);
            Arc::new(move |event| seen.lock().unwrap().push(event))
        };
        let host = Handle::new("chat", folder, from_json(settings).unwrap(), events);
        let mut chats = moonframe_chat::native();
        chats.start(&host).unwrap();
        Self { chats, host, seen }
    }

    fn send(&mut self, message: &Value) {
        let message = from_json(message).unwrap();
        self.chats.receive(&self.host, "shell", message);
    }

    /// What `found` finds in what the provider said, newest first.
    fn wait<T>(&mut self, what: &str, found: impl Fn(&Event) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.chats.tick(&self.host);
            if let Some(found) = self.seen.lock().unwrap().iter().rev().find_map(&found) {
                return found;
            }
            assert!(Instant::now() < deadline, "{what}: {}", self.last());
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn answer(&mut self, action: &'static str) -> Value {
        self.wait(action, move |event| match event {
            Event::Sent { msg, .. } => Some(to_json(msg)).filter(|msg| msg["action"] == action),
            _ => None,
        })
    }

    /// Waits for a chat that is live and shows `text`.
    fn shows(&mut self, text: &'static str) {
        self.wait(text, move |event| {
            let Event::Published { data, .. } = event else {
                return None;
            };
            let chat = to_json(data)["chats"][0].clone();
            (chat["status"] == "live" && chat["view"].to_string().contains(text)).then_some(())
        });
    }

    /// Waits until the history counts `total` chats, `unread` of them unread.
    fn counts(&mut self, total: u64, unread: u64) {
        self.wait("the history", move |event| {
            let Event::Published { data, .. } = event else {
                return None;
            };
            let history = &to_json(data)["history"];
            (history["total"] == total && history["unread"] == unread).then_some(())
        });
    }

    fn last(&self) -> Value {
        let seen = self.seen.lock().unwrap();
        let last = seen.iter().rev().find_map(|event| match event {
            Event::Published { data, .. } => Some(to_json(data)),
            _ => None,
        });
        last.unwrap_or_default()
    }
}

/// What a quiet chat ends with.
#[derive(Clone, Copy)]
enum Goes {
    Window,
    Quit,
    Crash,
}

/// Its program and the agent under it end, though nobody closes it.
fn a_quiet_chat_goes_with_its_window_or_its_app(folder: &Path) {
    let store = folder.join("quiet.json");
    let settings = json!({
        "starters": ["shell"], "program": std::env::current_exe().unwrap(),
        "cwd": folder, "store": store,
    });
    for goes in [Goes::Window, Goes::Quit, Goes::Crash] {
        let _ = std::fs::remove_file(folder.join(AGENT));
        // What a quit keeps for the next launch, which this process never is.
        let _ = std::fs::remove_file(&store);
        let mut app = App::with(folder, &settings);
        app.send(&json!({ "start": "claude", "quiet": true }));
        assert_eq!(app.answer("start")["ok"], true);
        let agent = app.wait("the quiet agent runs", |_| {
            std::fs::read_to_string(folder.join(AGENT))
                .ok()
                .filter(|agent| answers(agent))
        });
        app.wait("the quiet chat is live", |event| match event {
            Event::Published { data, .. } => {
                (to_json(data)["chats"][0]["status"] == "live").then_some(())
            },
            _ => None,
        });
        match goes {
            Goes::Window => {
                let closed = from_json(&json!({ "closed": true })).unwrap();
                app.chats.receive(&app.host, "", closed);
                assert_eq!(app.last()["chats"], json!([]));
            },
            Goes::Quit => {
                app.chats.quit(&app.host);
                drop(app);
            },
            Goes::Crash => {
                drop(app);
                assert!(answers(&agent), "a reload ended it");
                // As the next launch finds it: the app that started it is gone.
                let mut saved: Value =
                    serde_json::from_str(&std::fs::read_to_string(&store).unwrap()).unwrap();
                saved["chats"][0]["quiet"]["app"]["born"] = json!("another day");
                std::fs::write(&store, saved.to_string()).unwrap();
                app = App::with(folder, &settings);
                assert_eq!(app.last()["chats"], json!([]));
            },
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while answers(&agent) {
            assert!(Instant::now() < deadline, "its agent still runs");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn a_chat_starts_answers_outlives_the_app_and_ends(folder: &Path) {
    #[cfg(unix)]
    let _service = schedules::service(folder);
    let mut app = App::open(folder);
    #[cfg(unix)]
    schedules::enable(&mut app, folder);
    app.send(&json!({ "start": "claude" }));
    let started = app.answer("start");
    assert_eq!(started["ok"], true, "{started}");
    let chat = started["chat"].clone();
    // Sent while it starts: held, and sent as it attaches.
    app.send(&json!({ "prompt": "one", "chat": chat }));
    assert_eq!(app.answer("prompt")["ok"], true);
    app.shows("heard one");
    app.counts(1, 1);
    let agent = app.wait("the agent runs", |_| {
        std::fs::read_to_string(folder.join(AGENT)).ok()
    });
    assert!(answers(&agent));

    // The app quits: the chat goes on, and the next launch finds it as it was.
    drop(app);
    assert!(answers(&agent), "the agent ended with the app");
    let mut app = App::open(folder);
    app.shows("heard one");
    app.send(&json!({ "prompt": "two", "chat": chat }));
    app.shows("heard two");
    assert_eq!(app.answer("prompt")["ok"], true);

    // What was said before the app quit and since is found by its words.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.seen.lock().unwrap().clear();
        app.send(&json!({ "search": "one two" }));
        let found = app.answer("search");
        if found["hits"][0]["chat"] == chat {
            assert_eq!(found["hits"][0]["title"], "one");
            break;
        }
        assert!(Instant::now() < deadline, "{found}");
    }

    #[cfg(unix)]
    schedules::wake(&mut app, folder, &chat);
    // Closing it ends the program and the agent under it.
    app.send(&json!({ "close": chat }));
    assert_eq!(app.answer("close")["ok"], true);
    let deadline = Instant::now() + Duration::from_secs(10);
    while answers(&agent) {
        assert!(Instant::now() < deadline, "closing left the agent running");
        thread::sleep(Duration::from_millis(20));
    }
    app.counts(0, 0);
    a_quiet_chat_goes_with_its_window_or_its_app(folder);
    #[cfg(unix)]
    tools::are_saved_before_a_start_answers(&mut app);
}
