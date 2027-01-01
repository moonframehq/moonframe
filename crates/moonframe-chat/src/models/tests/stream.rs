//! From a Simple settings form through the actual worker and back into
//! Simple's Luau chat tree. No external accounts, tools or real models.
use {
    super::*,
    crate::tests::{host, simple_packages},
    moonframe_core::{AppLayer, Data, Persist, Roots, Workspace},
    moonframe_providers::{Event, Native, from_json, to_json},
    std::{
        cell::RefCell,
        collections::BTreeMap,
        env, fs,
        io::{BufRead, BufReader, Read, Write},
        net::{TcpListener, TcpStream},
        path::{Path, PathBuf},
        process::Command,
        rc::Rc,
        time::{Duration, Instant},
    },
};

/// Use the real component save/restore path with no desktop store.
#[derive(Default, Clone)]
struct Saved(Rc<RefCell<BTreeMap<String, Data>>>);

impl Persist for Saved {
    fn state(&self, key: &str) -> Option<Data> {
        self.0.borrow().get(key).cloned()
    }

    fn save_state(&self, key: &str, value: &Data) {
        self.0.borrow_mut().insert(key.to_owned(), value.clone());
    }

    fn topics(&self) -> BTreeMap<String, Data> {
        BTreeMap::new()
    }

    fn save_topic(&self, _: &str, _: &Data) {}
}

const HELPER: &str = "MOONFRAME_TEST_PROVIDER_HELPER";
const TALK: &str = "shell/agent-chat#talk-1";
const FIRST: &str = "FixtureStreamStarted";
const LAST: &str = "FixtureStreamFinished";
const INTERRUPT: &str = "FixtureWaitingForStop";
const RESUMED: &str = "FixtureResumed";

fn request(listener: &TcpListener, expected: &str) -> (TcpStream, Value) {
    let (mut stream, peer) = listener.accept().unwrap();
    assert!(peer.ip().is_loopback());
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(&mut stream);
    let mut header = String::new();
    while !header.ends_with("\r\n\r\n") {
        assert_ne!(reader.read_line(&mut header).unwrap(), 0);
    }
    assert!(
        header.starts_with(expected),
        "expected {expected:?}, got {:?}",
        header.lines().next()
    );
    let header = header.to_ascii_lowercase();
    let len = header
        .lines()
        .find_map(|l| l.strip_prefix("content-length: "))
        .map_or(0, |s| s.parse().unwrap());
    if len == 0 {
        return (stream, Value::Null);
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body).unwrap();
    let json: Value = serde_json::from_slice(&body).unwrap();
    if json["stream"] == false {
        return (stream, json);
    }
    assert_eq!(json["stream"], true);
    assert_eq!(json["model"], "fixture-model");
    assert!(
        json["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["function"]["name"] == "read_file")
    );
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    (stream, json)
}

fn delta(stream: &mut TcpStream, value: Value) {
    let event = json!({"choices":[{"delta":value}]});
    write!(stream, "data: {event}\r\n\r\n").unwrap();
    stream.flush().unwrap();
}

fn finish(mut stream: TcpStream, reason: &str) {
    let event = json!({"choices":[{"finish_reason":reason}]});
    write!(stream, "data: {event}\r\n\r\ndata: [DONE]\r\n\r\n").unwrap();
}

fn discover(listener: &TcpListener, path: &str) {
    let (mut socket, _) = request(listener, path);
    let body = r#"{"data":[{"id":"default-model"},{"id":"fixture-model"}]}"#;
    write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
}

fn serve(listener: TcpListener, gate: mpsc::Receiver<()>) {
    discover(&listener, "GET /v1/models ");
    let (mut probe, body) = request(&listener, "POST /v1/chat/completions ");
    assert_eq!(body["model"], "default-model");
    assert_eq!(body["max_tokens"], 1);
    let body = r#"{"choices":[{"message":{"content":"ok"}}]}"#;
    write!(probe,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
    drop(probe);
    discover(&listener, "GET /south/v1/models ");
    let (mut first, _) = request(&listener, "POST /v1/chat/completions ");
    delta(&mut first, json!({"content":FIRST}));
    gate.recv_timeout(Duration::from_secs(15)).unwrap();
    delta(
        &mut first,
        json!({"tool_calls":[{"index":0,"id":"fixture-read","function":{"name":"read_file","arguments":"{\"path\":\"fixture.txt\"}"}}]}),
    );
    finish(first, "tool_calls");
    let (mut last, body) = request(&listener, "POST /v1/chat/completions ");
    assert!(
        body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["role"] == "tool" && m.to_string().contains("from-fixture-file"))
    );
    delta(&mut last, json!({"content":LAST}));
    finish(last, "stop");
    let (mut stalled, body) = request(&listener, "POST /v1/chat/completions ");
    assert!(body["messages"].to_string().contains("Stop this stream"));
    delta(&mut stalled, json!({"content":INTERRUPT}));
    // The fixture never ends this stream. Stop must release the socket
    // before the next prompt, without resubmitting the call or its tool.
    let mut byte = [0];
    match stalled.read(&mut byte) {
        Ok(0) => {},
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {},
        result => panic!("expected a closed stream after Stop, got {result:?}"),
    }
    let (mut resumed, body) = request(&listener, "POST /v1/chat/completions ");
    assert!(body["messages"].to_string().contains("Continue the chat"));
    assert!(body["messages"].to_string().contains("from-fixture-file"));
    delta(&mut resumed, json!({"content":RESUMED}));
    finish(resumed, "stop");
    discover(&listener, "GET /edited/v1/models ");
}

fn offers(picker: &Value, choice: &Value) -> bool {
    picker["choices"]
        .as_array()
        .is_some_and(|list| list.iter().any(|option| &option["id"] == choice))
}

fn provider<'a>(snapshot: &'a Value, alias: &str) -> &'a Value {
    snapshot["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["alias"] == alias)
        .unwrap()
}

fn send(ws: &mut Workspace, to: &str, msg: Value) {
    ws.send(to, to, from_json(&msg).unwrap());
}

#[derive(Debug, PartialEq)]
enum Step {
    Open,
    Saved,
    Detected,
    Added,
    Selected,
    Chat,
    Streaming,
    Stopping,
    Resuming,
    FollowUp,
    Edit,
    SignOut,
    Disable,
}

#[test]
#[ignore = "set MOONFRAME_TEST_PROVIDER_HELPER to a local sheprd-acp built with lumen"]
fn simple_streams_before_approval_and_finishes_after_a_tool() {
    // The chat protocol derives its socket path from this process's state
    // directory. Relaunch with a short, private path and no credentials.
    let program = PathBuf::from(env::var_os(HELPER).unwrap());
    let Some(home) = env::var_os("MOONFRAME_ISOLATED_STREAM") else {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let status = Command::new(env::current_exe().unwrap())
            .env_clear()
            .env(HELPER, fs::canonicalize(program).unwrap())
            .env("MOONFRAME_ISOLATED_STREAM", dir.path())
            .env("HOME", dir.path())
            .env("XDG_CONFIG_HOME", dir.path().join("config"))
            .env("XDG_STATE_HOME", dir.path())
            .env("PATH", "/usr/bin:/bin")
            .args([
                "--ignored",
                "--exact",
                thread::current().name().unwrap(),
                "--nocapture",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        return;
    };
    let home = PathBuf::from(home);
    moonframe_providers::set_profile("simple");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
    let (release, gate) = mpsc::channel();
    let server = thread::spawn(move || serve(listener, gate));
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let user = home.join("user");
    let mods = user.join("mods");
    let cwd = mods.join("window-1");
    fs::create_dir_all(&cwd).unwrap();
    fs::write(cwd.join("fixture.txt"), "from-fixture-file").unwrap();
    let saved = Saved::default();
    let roots = Roots::profile(
        root.join("app"),
        simple_packages(&root),
        Some(AppLayer {
            path: root.join("apps/simple"),
            keep: vec![],
        }),
        None,
        user,
    );
    let open = || Workspace::open_with(roots.clone(), false, Some(Box::new(saved.clone())));
    let mut ws = open();
    let options = json!({"program":program,"agent":"lumen","models":"settings-models","starters":["shell"],"cwd":mods,"store":home.join("chats.json"),"suggests":false,"wakes":true,"history":true});
    let (host, seen) = host(&options.to_string(), &home);
    let mut chats = Chats::default();
    chats.isolated = true;
    chats.start(&host).unwrap();
    let mut step = Step::Open;
    let mut snapshot = Value::Null;
    let mut south_id = Value::Null;
    let mut old_south = Value::Null;
    let mut pinned = Value::Null;
    let mut refresh = false;
    let mut session = Value::Null;
    let mut original_thread = None;
    let mut follow_up_sent = false;
    let mut woke = false;
    let mut shown = false;
    let mut approved = false;
    let mut done = false;
    let mut latest = Value::Null;
    let until = Instant::now() + Duration::from_secs(45);
    while Instant::now() < until {
        chats.tick(&host);
        let events = std::mem::take(&mut *seen.lock().unwrap());
        for event in events {
            match event {
                Event::Published { data, .. } => {
                    latest = to_json(&data);
                    ws.set_host("chat", data);
                },
                Event::Sent { msg, to, .. } => {
                    let result = to_json(&msg);
                    if result["action"] == "prompt" {
                        assert_eq!(result["ok"], true, "{result}");
                    }
                    assert_ne!(result["event"], "error", "{result}");
                    ws.send("provider:chat", &to, msg);
                    if result["event"] != "result" {
                        continue;
                    }
                    // The Models page can remount and reload its inventory
                    // while the chat provider reopens. Deliver that result
                    // to Luau without advancing the edit sequence below.
                    if !matches!(step, Step::Resuming | Step::FollowUp) {
                        snapshot = result["snapshot"].clone();
                    }
                },
                _ => {},
            }
        }
        let chat = &latest["chats"][0];
        let view = &chat["view"];
        let picker = &latest["controls"]["moltis"]["model"];
        let live = &view["model"];
        let drawn = |ws: &Workspace| format!("{:?}", ws.slot(TALK).and_then(|s| s.view()));
        if !shown && view["rows"].to_string().contains(FIRST) && drawn(&ws).contains(FIRST) {
            release.send(()).unwrap();
            shown = true;
        }
        if !approved
            && let Some(permission) = view["permissions"].as_array().and_then(|p| p.first())
        {
            assert!(shown);
            assert!(permission.to_string().contains("fixture.txt"));
            // Manual approvals have kind "other" to keep auto-accept off.
            // Click the offered button, echoing this request's option id.
            let allow = permission["options"]
                .as_array()
                .unwrap()
                .iter()
                .find(|option| option["name"] == "Allow once")
                .unwrap_or_else(|| panic!("missing manual read approval: {permission}"));
            send(
                &mut ws,
                TALK,
                json!({"answer":permission["id"],"option":allow["id"]}),
            );
            approved = true;
        }
        let kept = |ws: &Workspace| {
            assert!(ws.problems().is_empty(), "{:?}", ws.problems());
            assert!(drawn(ws).contains("Unsent follow-up"));
        };
        let idle = view["status"] == "idle";
        if step == Step::Chat && approved && idle && drawn(&ws).contains(LAST) {
            assert_eq!(live["current"], pinned);
            session = chat["session"].clone();
            assert!(session.is_string());
            refresh = lock(&chats.state).chats[0]
                .transcript
                .as_ref()
                .unwrap()
                .options
                .iter()
                .any(|option| option.id == "refresh_models");
            send(
                &mut ws,
                TALK,
                json!({"msg":"send","value":"Stop this stream"}),
            );
            step = Step::Streaming;
        } else if step == Step::Streaming && drawn(&ws).contains(INTERRUPT) {
            send(&mut ws, TALK, json!("stop"));
            step = Step::Stopping;
        } else if step == Step::Stopping && idle {
            // Exercise the current helper's cold restart. On the legacy
            // fixture keep using the original worker after cancellation.
            if refresh {
                let (endpoint, pid) = {
                    let state = lock(&chats.state);
                    let chat = &state.chats[0];
                    (chat.endpoint.clone().unwrap(), chat.pid.unwrap())
                };
                original_thread = lock(&chats.state).chats[0].thread_id;
                assert!(original_thread.is_some());
                assert!(crate::program::alive(&endpoint));
                send(
                    &mut ws,
                    TALK,
                    json!({"msg":"draft","value":"Continue the chat"}),
                );
                ws.flush();
                drop(ws);
                drop(chats);
                crate::program::end(pid);
                // A crash can leave a Unix socket behind. Wait for the
                // process to exit without deleting that stale path.
                while crate::program::Process::of(pid).is_some() {
                    assert!(Instant::now() < until);
                    thread::sleep(Duration::from_millis(10));
                }
                seen.lock().unwrap().clear();
                ws = open();
                chats = Chats::default();
                chats.isolated = true;
                chats.start(&host).unwrap();
                let id = chat["id"].as_str().unwrap();
                assert_eq!(lock(&chats.state).chats[0].id, id);
                // The restored Simple shell issues open_past with wake.
                // Do not inject a synthetic Resume into the test.
            }
            step = Step::Resuming;
        } else if step == Step::Resuming && chat["status"] == "live" && idle {
            assert_eq!(chat["session"], session);
            assert_eq!(live["current"], pinned);
            if refresh {
                assert_eq!(lock(&chats.state).chats[0].thread_id, original_thread);
                assert!(woke);
                assert!(drawn(&ws).contains("Continue the chat"));
                assert!(!drawn(&ws).contains("Delivery unconfirmed"));
                let restored = lock(&chats.state);
                let transcript = restored.chats[0].transcript.as_ref().unwrap();
                assert_eq!(
                    transcript.thread.as_ref().unwrap().id,
                    original_thread.unwrap()
                );
                assert_eq!(
                    transcript.session.as_ref().unwrap().id,
                    session.as_str().unwrap()
                );
                drop(restored);
                send(&mut ws, TALK, json!("send-draft"));
                assert!(ws.problems().is_empty(), "{:?}", ws.problems());
                assert!(!drawn(&ws).contains("Your message is kept"));
            } else {
                send(
                    &mut ws,
                    TALK,
                    json!({"msg":"send","value":"Continue the chat"}),
                );
            }
            step = Step::FollowUp;
        } else if step == Step::FollowUp && idle && drawn(&ws).contains(RESUMED) {
            assert_eq!(live["current"], pinned);
            send(
                &mut ws,
                TALK,
                json!({"msg":"draft","value":"Unsent follow-up"}),
            );
            kept(&ws);
            send(&mut ws, PAGE, json!({"edit":south_id}));
            send(
                &mut ws,
                PAGE,
                json!({"field":"endpoint","value":endpoint.replace("/v1", "/edited/v1")}),
            );
            send(&mut ws, PAGE, json!("save"));
            step = Step::Edit;
        }
        if !snapshot.is_null() {
            let add = |ws: &mut Workspace, alias: &str, url: &str| {
                send(ws, PAGE, json!("add"));
                send(ws, PAGE, json!({"field":"alias","value":alias}));
                send(ws, PAGE, json!({"field":"endpoint","value":url}));
                send(ws, PAGE, json!("save"));
            };
            match step {
                Step::Open => {
                    add(&mut ws, "North", &endpoint);
                    step = Step::Saved;
                },
                Step::Saved => {
                    let north = provider(&snapshot, "North");
                    assert_eq!(north["models"][0]["status"], "untested");
                    send(
                        &mut ws,
                        PAGE,
                        json!({"op":"detect","id":north["id"],"model":"default-model"}),
                    );
                    send(&mut ws, PAGE, json!("confirm"));
                    step = Step::Detected;
                },
                Step::Detected => {
                    let north = provider(&snapshot, "North");
                    assert_eq!(north["models"][0]["status"], "supported");
                    assert_eq!(north["models"][1]["status"], "untested");
                    pinned = north["models"][1]["choice"].clone();
                    add(&mut ws, "South", &endpoint.replace("/v1", "/south/v1"));
                    step = Step::Added;
                },
                Step::Added => {
                    let south = provider(&snapshot, "South");
                    south_id = south["id"].clone();
                    old_south = south["models"][1]["choice"].clone();
                    assert_ne!(old_south, pinned);
                    send(&mut ws, PAGE, json!({"op":"select","choice":old_south}));
                    step = Step::Selected;
                },
                Step::Selected if picker["current"] == old_south => {
                    assert!(offers(picker, &pinned) && offers(picker, &old_south));
                    send(&mut ws, TALK, json!({"pick:setting:model":pinned}));
                    send(
                        &mut ws,
                        TALK,
                        json!({"msg":"send","value":"Read fixture.txt"}),
                    );
                    step = Step::Chat;
                },
                Step::Edit => {
                    let new_south = &provider(&snapshot, "South")["models"][1]["choice"];
                    assert_ne!(new_south, &old_south);
                    if !offers(picker, new_south) || (refresh && !offers(live, new_south)) {
                        thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    assert!(!offers(picker, &old_south));
                    assert_eq!(offers(live, &old_south), !refresh);
                    assert_eq!(live["current"], pinned);
                    send(
                        &mut ws,
                        PAGE,
                        json!({"op":"sign_out","id":provider(&snapshot,"North")["id"]}),
                    );
                    send(&mut ws, PAGE, json!("confirm"));
                    step = Step::SignOut;
                },
                Step::SignOut
                    if !offers(picker, &pinned) && (!refresh || !offers(live, &pinned)) =>
                {
                    kept(&ws);
                    if refresh {
                        assert_eq!(live["current"], "");
                        assert_eq!(chat["needs_model"], true);
                        send(&mut ws, TALK, json!("send-draft"));
                        kept(&ws);
                    }
                    send(
                        &mut ws,
                        PAGE,
                        json!({"op":"enable","id":provider(&snapshot,"South")["id"],"enabled":false}),
                    );
                    step = Step::Disable;
                },
                Step::Disable if picker.is_null() && (!refresh || live.is_null()) => {
                    if refresh {
                        assert_eq!(chat["needs_model"], true);
                    } else {
                        // An older session keeps only its original options.
                        assert_eq!(live["current"], pinned);
                        assert!(chat.get("needs_model").is_none());
                    }
                    kept(&ws);
                    done = true;
                    break;
                },
                _ => {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                },
            }
            snapshot = Value::Null;
        }
        for (provider, from, msg) in ws.take_outbox() {
            if provider != "chat" {
                continue;
            }
            let mut value = to_json(&msg);
            if step == Step::Resuming {
                assert!(value.get("prompt").is_none(), "resume replayed a prompt");
                if value["wake"] == true && value["open_past"] == chat["id"] {
                    woke = true;
                }
            }
            if step == Step::FollowUp && value.get("prompt").is_some() {
                assert!(!follow_up_sent, "duplicate after resume");
                assert_eq!(value["prompt"], "Continue the chat");
                follow_up_sent = true;
            }
            if step == Step::Disable {
                assert!(value.get("prompt").is_none());
            }
            if value.get("start").is_some() {
                assert_eq!(value["start"], "moltis");
                value["cwd"] = json!(cwd);
            }
            if [
                "start",
                "prompt",
                "models",
                "focus",
                "answer",
                "cancel",
                "resume",
                "open_past",
            ]
            .iter()
            .any(|key| value.get(key).is_some())
            {
                chats.receive(&host, &from, from_json(&value).unwrap());
            }
        }
        if step == Step::FollowUp {
            assert!(follow_up_sent, "missing follow-up prompt");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let chat = &latest["chats"][0];
    if chat["id"].is_string() {
        chats.receive(
            &host,
            TALK,
            from_json(&json!({"close":chat["id"]})).unwrap(),
        );
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    eprintln!("live model refresh advertised: {refresh}");
    assert!(
        done,
        "step={step:?}, shown={shown}, approved={approved}, status={}, turn={}, permissions={}, resumed={}",
        chat["status"],
        chat["view"]["status"],
        chat["view"]["permissions"].as_array().map_or(0, Vec::len),
        chat["view"]["rows"].to_string().contains(RESUMED)
    );
    server.join().unwrap();
}
