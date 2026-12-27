//! Chats copied from another computer: here, this one with another home folder.

use super::*;

const PROJECT: &str = "/srv/shop";

struct App {
    past: Past,
    host: Handle,
    seen: Arc<Mutex<Vec<Event>>>,
    asked: usize,
    // Kept until the end: the app's home.
    home: tempfile::TempDir,
}

impl App {
    /// An app whose only other computer runs scripts with `command`.
    fn new(command: &[&str]) -> Self {
        let home = tempfile::tempdir().unwrap();
        let (seen, events) = watch();
        let settings = json!({
            "readers": ["shell"], "components": ["window-*/chats-window"],
            "machines": [{ "id": "Box", "name": "The box", "command": command }],
        });
        let settings = moonframe_providers::from_json(&settings).unwrap();
        let host = Handle::new("past", Path::new("."), settings, events);
        let mut past = Past::default();
        past.home = Some(home.path().to_owned());
        past.start(&host).unwrap();
        Self {
            past,
            host,
            seen,
            asked: 0,
            home,
        }
    }

    fn asks(&mut self, from: &str, mut message: Value) -> Value {
        self.asked += 1;
        let id = format!("ask-{}", self.asked);
        message["id"] = json!(id);
        let message = moonframe_providers::from_json(&message).unwrap();
        self.past.receive(&self.host, from, message);
        answered(&self.seen, &id)
    }

    fn ask(&mut self, message: Value) -> Value {
        self.asks("shell", message)
    }

    fn copies(&self) -> usize {
        let copies = fs::read_dir(self.home.path().join("copies"));
        copies.map_or(0, Iterator::count)
    }
}

/// Runs scripts as a login there would, with `home` and nothing of ours.
fn command(home: &Path) -> Vec<String> {
    let home = format!("HOME={}", home.display());
    let words = [
        "/usr/bin/env",
        "-i",
        &home,
        "PATH=/usr/bin:/bin:/usr/sbin:/opt/homebrew/bin",
    ];
    let words = words.into_iter().chain(["/bin/sh", "-c"]);
    words.map(str::to_owned).collect()
}

fn app(home: &Path) -> App {
    let command = command(home);
    App::new(&command.iter().map(String::as_str).collect::<Vec<_>>())
}

#[test]
fn another_computers_chats_are_copied_read_and_forgotten() {
    let there = home();
    let line =
        json!({ "type": "user", "cwd": PROJECT, "message": { "content": "Always use pnpm here" } });
    let tool = json!({ "type": "user", "cwd": PROJECT, "message": { "content": [{ "type": "tool_result", "content": "hidden output" }] } });
    write(
        there.path(),
        ".claude/projects/-srv-shop/far.jsonl",
        &format!("{line}\n{tool}\n"),
        1,
    );
    let mut app = app(there.path());

    let hosts = app.ask(json!({ "hosts": true }));
    assert_eq!(
        hosts["hosts"],
        json!([{ "id": "Box", "name": "The box", "state": "new" }])
    );
    let none = app.ask(json!({ "find": true }));
    assert_eq!(none["total"], 0, "nothing is read unasked");

    let copied = app.ask(json!({ "import": "Box" }));
    assert_eq!(copied["ok"], true, "{copied}");
    let host = &copied["hosts"][0];
    assert_eq!(host["state"], "copied");
    assert_eq!(host["chats"], 7, "{host}");
    assert_eq!(host["agents"].as_array().unwrap().len(), 6, "{host}");

    let found = app.ask(json!({ "find": true, "folders": true }));
    let rows = found["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    assert!(
        rows.iter()
            .all(|row| row["host"] == "The box" && row.get("gone").is_none())
    );
    let far = rows.iter().find(|row| row["session"] == "far").unwrap();
    assert_eq!(far["repo"], "Box:/srv/shop");
    assert_eq!(far["repo_name"], "shop on The box");
    // What tools answered stays there.
    let copy = app
        .home
        .path()
        .join("copies/host-_42ox/claude/-srv-shop/far.jsonl");
    assert!(!fs::read_to_string(copy).unwrap().contains("hidden output"));

    let open = json!({ "read": { "app": "opencode", "session": "open-1" } });
    let said = app.ask(open);
    assert_eq!(said["messages"][1]["text"], "Groceries rose.");
    let learned =
        json!({ "gather": { "apps": ["claude"], "projects": ["Box:/srv/shop"] }, "days": 365 });
    let learned = app.ask(learned);
    assert_eq!(
        learned["chats"][0]["lines"],
        json!(["Always use pnpm here"])
    );

    // Only here can one be carried on, and only those here are offered.
    let on = app.ask(json!({ "carry_on": { "app": "claude", "session": "far" } }));
    assert_eq!(on["ok"], false);
    assert_eq!(app.ask(json!({ "list": true }))["rows"], json!([]));

    let gone = app.ask(json!({ "forget": "Box" }));
    assert_eq!(gone["hosts"][0]["state"], "new");
    assert_eq!(app.ask(json!({ "find": true }))["total"], 0);
    assert_eq!(app.copies(), 0);
}

#[test]
fn a_newer_copy_takes_the_place_of_the_one_before() {
    let there = home();
    let mut app = app(there.path());
    app.ask(json!({ "import": "Box" }));
    fs::remove_dir_all(there.path().join(".pi")).unwrap();
    let again = app.ask(json!({ "import": "Box" }));
    assert_eq!(again["hosts"][0]["chats"], 5);
    assert_eq!(app.copies(), 1);
}

#[test]
fn a_computer_that_fails_says_why_and_leaves_the_last_copy() {
    let there = home();
    let mut words = command(there.path());
    // Reached while the file is there.
    let up = there.path().join("up");
    fs::write(&up, "").unwrap();
    let script = format!(
        "test -e '{}' || exit 255; exec /bin/sh -c \"$1\"",
        up.display()
    );
    words.extend([script, "x".to_owned()]);
    let mut app = App::new(&words.iter().map(String::as_str).collect::<Vec<_>>());
    app.ask(json!({ "import": "Box" }));
    fs::remove_file(&up).unwrap();
    let failed = app.ask(json!({ "import": "Box" }));
    assert_eq!(failed["ok"], false);
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("can't be reached"),
        "{failed}"
    );
    let host = &app.ask(json!({ "hosts": true }))["hosts"][0];
    assert_eq!(
        (&host["state"], &host["chats"]),
        (&json!("copied"), &json!(6))
    );
    assert!(host["error"].is_string());
    assert_eq!(app.copies(), 1);
}

#[test]
fn a_window_an_agent_wrote_reaches_no_computer() {
    let there = home();
    let mut app = app(there.path());
    for message in [
        json!({ "import": "Box" }),
        json!({ "hosts": true }),
        json!({ "forget": "Box" }),
    ] {
        for from in ["window-1/chats-window", "window-1"] {
            let refused = app.asks(from, message.clone());
            assert_eq!(refused["ok"], false, "{from}: {message}");
        }
    }
    assert_eq!(app.copies(), 0);
    let found = app.asks("window-1/chats-window", json!({ "find": true }));
    assert_eq!(found["ok"], true);
}

#[test]
fn two_computers_chats_of_one_id_are_told_apart() {
    let there = home();
    let mut app = app(there.path());
    // The same agent's database here, with a chat that has another's id.
    let from = there.path().join(".local/share/opencode/opencode.db");
    let to = app.home.path().join(".local/share/opencode/opencode.db");
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    fs::copy(from, &to).unwrap();
    let database = rusqlite::Connection::open(&to).unwrap();
    database
        .execute(
            "UPDATE session SET title = 'Had here', directory = '/mine'",
            [],
        )
        .unwrap();
    app.ask(json!({ "import": "Box" }));
    let found = app.ask(json!({ "find": true, "apps": ["opencode"], "folders": true }));
    let rows = found["rows"].as_array().unwrap();
    let mut titles: Vec<_> = rows
        .iter()
        .map(|row| (row["title"].as_str().unwrap(), row["host"].as_str()))
        .collect();
    titles.sort_unstable();
    assert_eq!(titles, [
        ("Had here", None),
        ("Spending by month", Some("The box"))
    ]);
    let on = app.ask(json!({ "carry_on": { "app": "opencode", "session": "open-1" } }));
    assert_eq!(on["ok"], true, "{on}");
}
