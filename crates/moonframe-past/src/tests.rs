// keep-sorted start
#[cfg(unix)]
mod elsewhere;
mod find;
mod latest;
mod opencode;
mod window;
// keep-sorted end

use {
    super::*,
    moonframe_providers::Event,
    std::{
        fs,
        path::Path,
        sync::Mutex,
        time::{Duration, Instant, SystemTime},
    },
};

const NOTE: &str = "<sheprd device=\\\"phone\\\">\\nNot the <b>user</b>.\\n</sheprd>";

fn write(home: &Path, path: &str, text: &str, minutes_ago: u64) {
    let path = home.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    let at = SystemTime::now() - Duration::from_secs(minutes_ago * 60);
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(at).unwrap();
}

/// A home where each agent has one chat, in the format it writes.
fn home() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let work = home.join("notes");
    fs::create_dir_all(&work).unwrap();
    // As JSON holds it: Windows paths have backslashes.
    let cwd = serde_json::to_string(&work).unwrap();
    write(
        home,
        ".claude/projects/-notes/claude-1.jsonl",
        &format!(
            r#"{{"type":"queue-operation","sessionId":"claude-1"}}
{{"type":"user","isMeta":true,"cwd":{cwd},"message":{{"content":"Caveat"}}}}
{{"type":"user","cwd":{cwd},"message":{{"content":[{{"type":"text","text":"{NOTE}Plan the Japan trip\nTen days"}}]}}}}
{{"type":"assistant","message":{{"content":[{{"type":"text","text":"**Kyoto** first."}}]}}}}
{{"type":"assistant","message":{{"content":[{{"type":"tool_use","name":"Bash"}}]}}}}
"#
        ),
        1,
    );
    write(
        home,
        ".codex/sessions/2026/12/23/rollout-1-codex-1.jsonl",
        &format!(
            r##"{{"type":"session_meta","payload":{{"id":"codex-1","cwd":{cwd},"source":"cli"}}}}
{{"type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"# AGENTS.md instructions for x"}}]}}}}
{{"type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"<environment_context>x</environment_context>"}}]}}}}
{{"type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"Fix the login test"}}]}}}}
{{"type":"response_item","payload":{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":"It waits now."}}]}}}}
"##
        ),
        2,
    );
    write(
        home,
        ".copilot/session-state/copilot-1/events.jsonl",
        &format!(
            r#"{{"type":"session.start","data":{{"sessionId":"copilot-1","context":{{"cwd":{cwd}}}}}}}
{{"type":"user.message","data":{{"content":"Name the release"}}}}
{{"type":"assistant.message","data":{{"content":"Harbor."}}}}
{{"type":"assistant.message","data":{{"content":""}}}}
"#
        ),
        3,
    );
    write(
        home,
        ".gemini/tmp/notes/.project_root",
        work.to_str().unwrap(),
        0,
    );
    write(
        home,
        ".gemini/tmp/notes/chats/session-1.jsonl",
        r#"{"sessionId":"gemini-1","projectHash":"x","kind":"main"}
{"$set":{"messages":[{"type":"user","content":[{"text":"Meals for the week"}]}]}}
{"type":"gemini","content":"Five dinners."}
"#,
        4,
    );
    write(
        home,
        ".pi/agent/sessions/--notes--/1_pi-1.jsonl",
        &format!(
            r#"{{"type":"session","id":"pi-1","cwd":{cwd}}}
{{"type":"message","message":{{"role":"user","content":"Outline the talk"}}}}
{{"type":"message","message":{{"role":"assistant","content":[{{"type":"text","text":"Open with the outage."}}]}}}}
"#
        ),
        5,
    );
    let database = home.join(".local/share/opencode/opencode.db");
    fs::create_dir_all(database.parent().unwrap()).unwrap();
    let database = rusqlite::Connection::open(database).unwrap();
    database
        .execute_batch(
            "CREATE TABLE session (id TEXT, parent_id TEXT, directory TEXT, title TEXT,
                                   time_updated INTEGER, time_archived INTEGER);
             CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
             CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT,
                                time_created INTEGER, data TEXT);
             INSERT INTO message VALUES ('m1', 'open-1', 1, '{\"role\":\"user\"}'),
                                        ('m2', 'open-1', 2, '{\"role\":\"assistant\"}');
             INSERT INTO part VALUES
               ('p1', 'm1', 'open-1', 1, '{\"type\":\"text\",\"text\":\"Spending by month\"}'),
               ('p2', 'm2', 'open-1', 2, '{\"type\":\"text\",\"text\":\"Groceries rose.\"}');",
        )
        .unwrap();
    let now = chrono::Utc::now().timestamp_millis();
    let cwd = work.to_str().unwrap();
    for (id, parent, archived) in [
        ("open-1", None, None),
        ("child", Some("open-1"), None),
        ("archived", None, Some(1)),
    ] {
        database
            .execute(
                "INSERT INTO session VALUES (?1, ?2, ?3, 'New session - 2026', ?4, ?5)",
                (id, parent, cwd, now - 6 * 60_000, archived),
            )
            .unwrap();
    }
    dir
}

fn list(home: &Path) -> List {
    List::new(home, Arc::default())
}

fn asked(home: &Path, message: Value) -> Value {
    list(home).answer(&Ask::read(&message)).unwrap()
}

fn column(found: &Value, key: &str) -> Vec<String> {
    let rows = found["rows"].as_array().unwrap();
    rows.iter()
        .map(|row| row[key].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn every_agents_chats_are_listed_newest_first() {
    let home = home();
    let found = asked(home.path(), json!({}));
    let apps = ["claude", "codex", "copilot", "gemini", "pi", "opencode"];
    assert_eq!(column(&found, "app"), apps);
    assert_eq!(column(&found, "session"), [
        "claude-1",
        "codex-1",
        "copilot-1",
        "gemini-1",
        "pi-1",
        "open-1"
    ]);
    assert_eq!(column(&found, "title"), [
        "Plan the Japan trip",
        "Fix the login test",
        "Name the release",
        "Meals for the week",
        "Outline the talk",
        "Spending by month",
    ]);
    assert_eq!(column(&found, "reply"), [
        "Kyoto first.",
        "It waits now.",
        "Harbor.",
        "Five dinners.",
        "Open with the outage.",
        "Groceries rose.",
    ]);
    assert!(column(&found, "project").iter().all(|name| name == "notes"));
    assert_eq!(found["more"], false);
    // Each agent that has a list also has a chat in this test's home.
    let every = apps::roots(home.path());
    assert!(every.iter().all(|root| apps.contains(&root.app.id())));
}

#[test]
fn a_question_narrows_the_list() {
    let home = home();
    let pi = asked(home.path(), json!({ "app": "pi" }));
    assert_eq!(column(&pi, "app"), ["pi"]);
    let login = asked(home.path(), json!({ "search": " LOGIN " }));
    assert_eq!(column(&login, "session"), ["codex-1"]);
    let two = asked(home.path(), json!({ "limit": 2 }));
    assert_eq!(column(&two, "app"), ["claude", "codex"]);
    assert_eq!(two["more"], true);
}

#[test]
fn chats_that_are_not_the_users_to_carry_on_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let codex = |source: &str, cwd: &str| {
        format!(
            r#"{{"type":"session_meta","payload":{{"id":"x","cwd":"{cwd}","source":{source}}}}}
{{"type":"response_item","payload":{{"type":"message","role":"user","content":"Hi"}}}}
"#
        )
    };
    let day = ".codex/sessions/2026/12/23";
    write(
        home,
        &format!("{day}/rollout-1.jsonl"),
        &codex(r#"{"subagent":"review"}"#, "/x"),
        1,
    );
    write(
        home,
        &format!("{day}/rollout-2.jsonl"),
        &codex(r#""exec""#, "/x"),
        1,
    );
    let own = "/u/.config/moonframe/profiles/simple/mods/window-3";
    write(
        home,
        &format!("{day}/rollout-3.jsonl"),
        &codex(r#""cli""#, own),
        1,
    );
    // Codex's first releases, a cut line, and no file at all.
    let old = "{\"id\":\"x\",\"timestamp\":\"\",\"instructions\":null}\n{\"cut";
    write(home, &format!("{day}/rollout-4.jsonl"), old, 1);
    assert_eq!(column(&asked(home, json!({})), "app"), [""; 0]);
    // A folder that went away is said, as its chat can't start there.
    write(
        home,
        &format!("{day}/rollout-5.jsonl"),
        &codex(r#""cli""#, "/no/such"),
        1,
    );
    assert_eq!(asked(home, json!({}))["rows"][0]["gone"], true);
}

/// A search says when it stopped before the oldest chats, and goes on.
#[test]
fn a_search_goes_further_back_when_asked() {
    let home = home();
    let mut ask = Ask::read(&json!({ "search": "talk" }));
    ask.search_at_most(4);
    let mut list = list(home.path());
    let found = list.answer(&ask).unwrap();
    assert_eq!(column(&found, "app"), [""; 0]);
    assert_eq!(
        (&found["older"], &found["more"]),
        (&json!(true), &json!(false))
    );
    ask.search_at_most(6);
    let found = list.answer(&ask).unwrap();
    assert_eq!(column(&found, "app"), ["pi"]);
    assert_eq!(found["older"], false);
    let depth = |depth: u64| Ask::read(&json!({ "depth": depth })).searched();
    assert_eq!(depth(2), 2 * depth(1));
    assert_eq!(depth(0), depth(1));
}

#[test]
fn an_older_gemini_chat_is_read_however_long() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    write(home, ".gemini/tmp/notes/.project_root", "/notes", 0);
    let whole = json!({
        "sessionId": "gemini-2",
        "messages": [
            { "type": "info", "content": "x".repeat(2 << 20) },
            { "type": "user", "content": "Pick a paint" },
            { "type": "gemini", "content": "Sage.", "toolCalls": ["y".repeat(2 << 20)] },
        ],
    });
    let pretty = serde_json::to_string_pretty(&whole).unwrap();
    write(home, ".gemini/tmp/notes/chats/session-2.json", &pretty, 1);
    let found = asked(home, json!({}));
    assert_eq!(column(&found, "session"), ["gemini-2"]);
    assert_eq!(column(&found, "title"), ["Pick a paint"]);
    assert_eq!(column(&found, "reply"), ["Sage."]);
}

#[test]
fn a_chat_is_read_again_only_once_it_changed() {
    let home = home();
    let path = ".pi/agent/sessions/--notes--/1_pi-1.jsonl";
    let mut list = list(home.path());
    let ask = Ask::read(&json!({ "app": "pi" }));
    let title = |list: &mut List| column(&list.answer(&ask).unwrap(), "title");
    assert_eq!(title(&mut list), ["Outline the talk"]);
    let named = fs::read_to_string(home.path().join(path)).unwrap()
        + "{\"type\":\"session_info\",\"name\":\"Team talk\"}\n";
    write(home.path(), path, &named, 0);
    assert_eq!(title(&mut list), ["Team talk"]);
}

#[test]
fn the_users_words_are_told_from_the_notes_around_them() {
    let typed = |prompt: &str| typed(prompt);
    assert_eq!(
        typed("<a x=\"1\">n</a>\n<b>m</b>\n\n## Hi **you**\nmore").unwrap(),
        "Hi you"
    );
    assert_eq!(typed("<cut note with no end"), None);
    assert_eq!(typed("<a>only a note</a>"), None);
    assert_eq!(typed("< 5 minutes?").unwrap(), "< 5 minutes?");
    let long = typed(&"é".repeat(500)).unwrap();
    assert_eq!(long.chars().count(), 121);
}

type Seen = Arc<Mutex<Vec<Event>>>;

/// What a provider tells its host.
fn watch() -> (Seen, moonframe_providers::Events) {
    let seen = Seen::default();
    let told = Arc::clone(&seen);
    (
        seen,
        Arc::new(move |event| told.lock().unwrap().push(event)),
    )
}

/// The answer to `id`, once it is there.
fn answered(seen: &Seen, id: &str) -> Value {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        for event in seen.lock().unwrap().iter() {
            if let Event::Sent { msg, .. } = event
                && msg.get("reply").and_then(Data::as_str) == Some(id)
            {
                return to_json(msg);
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("no answer to {id}");
}

#[test]
fn only_the_readers_are_answered_and_the_agents_are_told_to_all() {
    let home = home();
    let (seen, events) = watch();
    let settings = moonframe_providers::from_json(&json!({ "readers": ["shell"] })).unwrap();
    let host = Handle::new("past", Path::new("."), settings, events);
    let mut past = Past::default();
    past.home = Some(home.path().to_owned());
    past.start(&host).unwrap();
    let ask =
        |id: &str| moonframe_providers::from_json(&json!({ "list": true, "id": id })).unwrap();
    let sent = |id: &str| answered(&seen, id);
    for (id, from) in [
        ("w", "window-1"),
        ("e", "acme:shell"),
        // Any mod may mount an instance of the shell, under a key it picks.
        ("i", "shell#x"),
        ("c", "shell#x/past-chats#list"),
        ("s", "scratch:shell/past-chats"),
    ] {
        past.receive(&host, from, ask(id));
        let refused = sent(id);
        assert_eq!(refused["ok"], false, "{from}");
        assert!(refused.get("rows").is_none(), "{from}");
    }
    for (id, from) in [("mod", "shell"), ("drawn", "shell/past-chats#list")] {
        past.receive(&host, from, ask(id));
        assert_eq!(sent(id)["rows"].as_array().unwrap().len(), 6, "{from}");
    }
    let published = || -> Vec<Value> {
        let seen = seen.lock().unwrap();
        seen.iter()
            .filter_map(|event| match event {
                Event::Published { data, .. } => Some(to_json(data)),
                _ => None,
            })
            .collect()
    };
    let told = published();
    // Asking again told nothing new, so nothing redraws.
    assert_eq!(told.len(), 1);
    assert_eq!(told[0]["apps"].as_array().unwrap().len(), 6);
    assert!(!told[0].to_string().contains("Japan"));

    // An agent whose chats went, or came, is seen without a restart.
    fs::remove_dir_all(home.path().join(".pi")).unwrap();
    let look = moonframe_providers::from_json(&json!({ "look": true })).unwrap();
    past.receive(&host, "shell/past-offer#offer", look);
    let started = Instant::now();
    while published().len() < 2 && started.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(published()[1]["apps"].as_array().unwrap().len(), 5);
}

/// How long this computer's own chats take, told in numbers only:
/// `cargo test -p moonframe-past --release -- --ignored --nocapture`.
#[test]
#[ignore = "reads the user's own chats"]
fn time_this_computers_chats() {
    let home = std::env::home_dir().unwrap();
    for root in apps::roots(&home) {
        let mut list = list(&home);
        let started = Instant::now();
        let found = apps::find(&root).len();
        let looked = started.elapsed();
        // None match, so it opens as many as a search may.
        let ask = |words: &str| Ask::read(&json!({ "app": root.app.id(), "search": words }));
        list.answer(&ask("zzzz")).unwrap();
        let searched = started.elapsed();
        let rows = list.answer(&ask("")).unwrap();
        println!(
            "{}: {found} found in {looked:?}, searched by {searched:?}, {} listed by {:?}",
            root.app.name(),
            column(&rows, "app").len(),
            started.elapsed()
        );
    }
    let mut list = list(&home);
    for page in ["first", "next"] {
        let started = Instant::now();
        list.answer(&Ask::read(&json!({}))).unwrap();
        println!("{page} page: {:?}", started.elapsed());
    }
}
