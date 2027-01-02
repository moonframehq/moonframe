//! Real scheduler, real stdio bridge and native chat provider. Only the ACP
//! agent is simulated. No user profile or provider account participates.
use {
    super::*,
    herdr_chat_protocol::{CommandId, TurnEnd, TurnSummary},
    std::{fs, io::Write, process::Child},
};

pub(super) struct Service(Child);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) fn service(folder: &Path) -> Service {
    let dir = folder.join("chats.schedules");
    fs::create_dir_all(folder.join("mods/window-1")).unwrap();
    moonframe_providers::set_editable(moonframe_providers::Editable {
        layers: vec![("user".into(), folder.into())],
        ..Default::default()
    });
    let command = |op: &str| {
        let mut p = Program::new(std::env::current_exe().unwrap());
        p.args(["mcp", "scheduler", op]).arg(&dir);
        p
    };
    let out = command("init").output().unwrap();
    assert!(out.status.success());
    fs::write(
        dir.join("operator"),
        String::from_utf8(out.stdout).unwrap().trim(),
    )
    .unwrap();
    let child = Service(command("serve").spawn().unwrap());
    let end = Instant::now() + Duration::from_secs(5);
    while !dir.join("s").exists() {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(10));
    }
    child
}

pub(super) fn ui(app: &mut App, msg: Value) {
    app.chats
        .receive(&app.host, "schedules", from_json(&msg).unwrap());
}
pub(super) fn snapshot(app: &mut App, found: impl Fn(&Value) -> bool) -> Value {
    app.wait("scheduler snapshot", |e| {
        let Event::Sent { to, msg, .. } = e else {
            return None;
        };
        if to != "schedules" {
            return None;
        }
        let mut v = to_json(msg)["schedules"].take();
        assert!(v["error"].is_null(), "{v}");
        found(&v).then(|| v.take())
    })
}

pub(super) fn enable(app: &mut App, folder: &Path) {
    app.send(&json!({"scheduler":"enable"}));
    ui(app, json!({"scheduler":"refresh"}));
    snapshot(app, |v| v["enabled"] == false);
    assert!(!folder.join("chats.schedules/enabled").exists());
    ui(app, json!({"scheduler":"enable"}));
    snapshot(app, |v| v["enabled"] == true);
}

pub(super) fn session(t: &mut Transcript, args: &[String]) {
    let offered = |w: &&[String]| w[0] == "--mcp-server" && w[1].contains("moonframe-scheduler");
    // Only a chat of a window's is offered it.
    let Some(server) = args.windows(2).find(offered) else {
        return;
    };
    fs::write(
        Path::new(&std::env::var_os(FOLDER).unwrap()).join("offer"),
        &server[1],
    )
    .unwrap();
    t.session = Some(serde_json::from_value(json!({"id":"session","cwd":"window-1"})).unwrap());
}

/// What the stand-in agent says to a wake, once it has the prompt it should.
fn answer(text: &str) -> String {
    #[cfg(feature = "events")]
    if let Some(answer) = plugin_events::answer(text) {
        return answer;
    }
    assert!(text.contains("check new items") && text.contains("New article"));
    "scheduled answer".to_owned()
}

pub(super) fn run(
    t: &mut Transcript,
    cursor: &mut Cursor,
    id: CommandId,
    text: String,
) -> Vec<ServerMessage> {
    let answer = answer(&text);
    let mut answers = vec![];
    for kind in [
        EntryKind::User {
            text,
            files: 0,
            note: None,
            guest: None,
        },
        EntryKind::Agent { text: answer },
        EntryKind::Turn(TurnSummary {
            end: TurnEnd::Done,
            duration_ms: 1,
            ended_ms: None,
            patch: None,
            tokens: None,
        }),
    ] {
        let entry = Entry {
            id: EntryId(t.entries.len() as u64 + 1),
            kind,
        };
        let change = Change::Push { entry };
        t.apply(&change).unwrap();
        cursor.seq += 1;
        answers.push(ServerMessage::Change {
            change,
            cursor: *cursor,
        });
    }
    // Server may send the command ACK after the entire turn.
    answers.push(ServerMessage::Ack { id, rejected: None });
    answers
}

/// Proposes a schedule as the chat's agent, through its bridge. Gives what
/// the bridge said.
pub(super) fn propose(folder: &Path, arguments: &Value) -> String {
    let offer: Value = serde_json::from_slice(&fs::read(folder.join("offer")).unwrap()).unwrap();
    let mut bridge = Program::new(offer["command"].as_str().unwrap())
        .args(
            offer["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap()),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = bridge.stdin.take().unwrap();
    for msg in [
        json!({"id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","clientInfo":{},"capabilities":{}}}),
        json!({"method":"notifications/initialized"}),
        json!({"id":2,"method":"tools/call","params":{"name":"schedule_propose","arguments":arguments}}),
    ] {
        let mut msg = msg;
        msg["jsonrpc"] = json!("2.0");
        writeln!(input, "{msg}").unwrap();
    }
    drop(input);
    let out = bridge.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}

pub(super) fn approve(review: &Value) -> Value {
    json!({"scheduler":"approve","review_id":review["review_id"],"identity":review["identity"]})
}

/// Asks for a check now, as the user does with a click, which needs no review.
#[cfg(feature = "events")]
pub(super) fn run_now(app: &mut App, job: &Value) {
    app.seen.lock().unwrap().clear();
    ui(
        app,
        json!({"scheduler":"run_now","job_id":job["job_id"],"revision":job["revision"]}),
    );
}

pub(super) fn wake(app: &mut App, folder: &Path, chat: &Value) {
    ui(
        app,
        json!({"scheduler":"feeds","items":[{"id":"a","title":"Already seen"}]}),
    );
    // Serialize the initial source publication before proposing a watch.
    let reminder = json!({"scheduler":"save","token":1,"kind":"notify","title":"Inbox check","text":"hello",
        "trigger":{"kind":"calendar","days":"daily","time":"09:00","zone":"UTC"}});
    ui(app, reminder);
    let made = snapshot(app, |v| v["jobs"][0]["plan"]["title"] == "Inbox check")["jobs"][0].clone();
    app.seen.lock().unwrap().clear();
    ui(
        app,
        json!({"scheduler":"delete","job_id":made["job_id"],"revision":made["revision"]}),
    );
    snapshot(app, |v| v["jobs"] == json!([]));
    app.seen.lock().unwrap().clear();
    let line = propose(
        folder,
        &json!({
            "request_id":"daily","plan":{"title":"Daily check","trigger":{"kind":"calendar","days":"daily","time":"09:00","zone":"UTC"},
            "action":{"id":"source.latest","version":1,"input":{"source":"simple-feeds"}},
            "delivery":{"kind":"wake_conversation","target":"current","when":"changed","instruction":"check new items",
            "mode":"repeat","expires_in":"30d","limits":{"turns":1,"wall_seconds":120}}}}),
    );
    assert!(line.contains("review_id"), "{line}");
    let review =
        snapshot(app, |v| v["reviews"][0]["plan"]["title"] == "Daily check")["reviews"][0].clone();
    assert_eq!(review["identity"]["chat"], *chat, "{review}");
    assert!(!app.last().to_string().contains("check new items"));
    ui(app, approve(&review));
    let job = snapshot(app, |v| v["jobs"][0]["state"] == "active")["jobs"][0].clone();
    app.send(&json!({"auto_hold":true,"chat":chat}));
    ui(app, json!({"scheduler":"select","job_id":job["job_id"]}));
    ui(
        app,
        json!({"scheduler":"run_now","job_id":job["job_id"],"revision":job["revision"]}),
    );
    // The user's own click needs no review, and what it did is on the page.
    let ran = snapshot(app, |v| v["runs"][0]["run"]["state"] == "unchanged");
    assert_eq!(ran["reviews"], json!([]));
    let row = &ran["jobs"][0];
    assert_eq!(row["plan"]["title"], "Daily check");
    assert_eq!(row["chat"], *chat);
    assert!(
        row["next"]["time"].is_string() && row["last"]["day"].is_string(),
        "{row}"
    );
    assert!(row["ends"]["date"].is_string(), "{row}");
    assert!(
        (6..=8).contains(&row["week"].as_array().unwrap().len()),
        "{row}"
    );
    assert!(!app.last().to_string().contains("scheduled answer"));
    app.seen.lock().unwrap().clear();
    ui(
        app,
        json!({"scheduler":"feeds","items":[{"id":"b","title":"New article"}]}),
    );
    ui(
        app,
        json!({"scheduler":"run_now","job_id":job["job_id"],"revision":job["revision"]}),
    );
    snapshot(app, |v| v["runs"][0]["deliveries"][0]["state"] == "pending");
    assert!(!app.last().to_string().contains("scheduled answer"));
    app.send(&json!({"auto_hold":false,"chat":chat}));
    app.shows("scheduled answer");
    snapshot(app, |v| {
        v["runs"][0]["deliveries"][0]["state"] == "completed"
    });
    let click = |op: &str, job: &Value| json!({"scheduler":op,"job_id":job["job_id"],"revision":job["revision"]});
    ui(app, click("pause", &job));
    let paused = snapshot(app, |v| v["jobs"][0]["state"] == "paused")["jobs"][0].clone();
    assert!(paused["next"].is_null() && paused["week"] == json!([]));
    ui(app, click("resume", &paused));
    let resumed = snapshot(app, |v| {
        v["jobs"][0]["state"] == "active" && v["jobs"][0]["revision"] == 3
    });
    assert_eq!(resumed["reviews"], json!([]));
    ui(app, click("delete", &resumed["jobs"][0]));
    snapshot(app, |v| v["jobs"] == json!([]));
}
