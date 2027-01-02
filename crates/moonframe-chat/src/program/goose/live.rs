//! Opt-in round trip with both real binaries. Only the model is a fixture.
use {
    crate::{
        Chats, lock, program,
        tests::{host, published, replies},
    },
    moonframe_providers::{Native, from_json},
    serde_json::{Value, json},
    std::{
        env,
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        path::PathBuf,
        process::Command,
        thread,
        time::{Duration, Instant},
    },
};

fn model(listener: TcpListener) {
    for connection in listener.incoming() {
        let mut stream = connection.unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&stream);
        let mut header = String::new();
        while !header.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut header).unwrap(), 0);
        }
        if header.starts_with("GET ") {
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{{\"data\":[]}}").unwrap();
            continue;
        }
        let size = header
            .to_ascii_lowercase()
            .lines()
            .find_map(|line| line.strip_prefix("content-length: ")?.parse().ok())
            .unwrap();
        let mut body = vec![0; size];
        reader.read_exact(&mut body).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap()["stream"],
            true
        );
        let data = json!({
            "id":"chatcmpl-test", "model":"gpt-4o", "created":1,
            "choices":[{"index":0,"delta":{"role":"assistant","content":"GooseFixtureAnswer"},"finish_reason":"stop"}],
            "usage":{"prompt_tokens":1,"completion_tokens":2,"total_tokens":3}
        });
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {data}\n\ndata: [DONE]\n\n").unwrap();
    }
}

#[test]
#[ignore = "needs goose and sheprd-acp on PATH"]
fn simple_opens_prompts_and_reloads_goose() {
    // The chat socket and Goose's configuration are process-wide. Run
    // alone with a private home, a loopback endpoint and no credentials.
    let Some(home) = env::var_os("MOONFRAME_GOOSE_TEST_HOME") else {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || model(listener));
        let status = Command::new(env::current_exe().unwrap())
            .env_clear()
            .env("MOONFRAME_GOOSE_TEST_HOME", home.path())
            .env("HOME", home.path())
            .env("XDG_STATE_HOME", home.path())
            .env("GOOSE_PATH_ROOT", home.path())
            .env("GOOSE_PROVIDER", "openai")
            .env("GOOSE_MODEL", "gpt-4o")
            .env("OPENAI_API_KEY", "fixture")
            .env("OPENAI_HOST", endpoint)
            .env("GOOSE_DISABLE_KEYRING", "1")
            .env("PATH", env::var_os("PATH").unwrap())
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
    let options =
        json!({"starters":["shell"], "asks":true, "store":home.join("chats.json"), "cwd":home});
    let (host, seen) = host(&options.to_string(), &home);
    let mut app = Chats::default();
    app.start(&host).unwrap();
    let wait = |app: &mut Chats, done: &dyn Fn(&Value) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            app.tick(&host);
            let state = published(&seen);
            if done(&state) {
                return state["chats"][0].clone();
            }
            let chat = &state["chats"][0];
            if chat["status"] == "failed" || Instant::now() >= deadline {
                if let Some(pid) = lock(&app.state).chats.first().and_then(|chat| chat.pid) {
                    program::end(pid);
                }
                panic!(
                    "agents {} chat {} replies {:?}",
                    state["agents"],
                    chat,
                    replies(&seen)
                );
            }
            thread::sleep(Duration::from_millis(20));
        }
    };
    wait(&mut app, &|s| s["controls"]["goose"]["name"] == "Goose");
    let send =
        |app: &mut Chats, value: Value| app.receive(&host, "shell", from_json(&value).unwrap());
    send(&mut app, json!({"start":"goose"}));
    let ready = |s: &Value| {
        let chat = &s["chats"][0];
        chat["session"].is_string() && chat["view"]["status"] == "idle" && chat["status"] == "live"
    };
    let first = wait(&mut app, &ready);
    send(&mut app, json!({"prompt":"Say hello", "chat":first["id"]}));
    let answered = |s: &Value| {
        ready(s)
            && s["chats"][0]["view"]["rows"]
                .to_string()
                .contains("GooseFixtureAnswer")
    };
    wait(&mut app, &answered);
    let pid = lock(&app.state).chats[0].pid.unwrap();
    program::end(pid);
    wait(&mut app, &|s| s["chats"][0]["status"] == "ended");
    send(&mut app, json!({"resume":first["id"]}));
    let loaded = wait(&mut app, &answered);
    send(&mut app, json!({"close":first["id"]}));
    assert_eq!(first["view"]["mode"]["current"], "approve");
    assert_eq!(first["session"], loaded["session"]);
    assert_eq!(loaded["agent"], "goose");
}
