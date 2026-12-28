//! The plugins of `examples/plugins`, each in the apps it is for: the starter
//! app, Simple, or both.
use {
    super::*,
    crate::{AppLayer, Request, Roots, SHELL},
    serde_json::{Value, json},
};

/// A user folder that lasts as long as the workspace, and the workspace.
pub(super) type Opened = (tempfile::TempDir, Workspace);

fn open(app: Option<&str>, plugin: &str) -> Opened {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut packages = vec![root.join("examples/plugins").join(plugin)];
    let layer = app.map(|app| {
        packages.insert(0, root.join("examples/projects"));
        AppLayer {
            // A product in apps/, else a sample in examples/.
            path: ["apps", "examples"]
                .map(|top| root.join(top).join(app))
                .into_iter()
                .find(|path| path.is_dir())
                .unwrap_or_else(|| root.join("examples").join(app)),
            keep: Vec::new(),
        }
    });
    let roots = Roots::profile(
        root.join("app"),
        packages,
        layer,
        None,
        user.path().join("user"),
    );
    let mut ws = Workspace::open(roots, false);
    ws.take_outbox();
    fine(&ws);
    assert!(ws.slot(plugin).is_some(), "{plugin} is not there");
    (user, ws)
}

pub(super) fn simple(plugin: &str) -> Opened {
    open(Some("simple"), plugin)
}

fn starter(plugin: &str) -> Opened {
    open(None, plugin)
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

pub(super) fn data(value: Value) -> Data {
    match value {
        Value::Null => Data::Nil,
        Value::Bool(value) => value.into(),
        Value::Number(value) => value
            .as_i64()
            .map_or_else(|| Data::Number(value.as_f64().unwrap()), Data::Integer),
        Value::String(value) => value.as_str().into(),
        Value::Array(values) => Data::List(values.into_iter().map(data).collect()),
        Value::Object(fields) => Data::map(
            fields
                .iter()
                .map(|(key, value)| (key.as_str(), data(value.clone()))),
        ),
    }
}

/// What the mod itself does with a click or an answer of `from`.
pub(super) fn tell(ws: &mut Workspace, from: &str, plugin: &str, msg: Value) {
    ws.send(from, plugin, data(msg));
    fine(ws);
}

pub(super) fn host(ws: &mut Workspace, key: &str, value: Value) {
    ws.set_host(key, data(value));
    fine(ws);
}

pub(super) fn words(ws: &Workspace, plugin: &str) -> String {
    fn walk(node: &Node, out: &mut Vec<String>) {
        match node {
            Node::Text(text) => out.push(text.text.to_string()),
            Node::Button(button) => out.push(button.label.clone()),
            Node::Stack(stack) => stack.children.iter().for_each(|child| walk(child, out)),
            Node::Panel(panel) => panel.children.iter().for_each(|child| walk(child, out)),
            Node::Popover(popover) => {
                popover.anchor.iter().for_each(|child| walk(child, out));
                if popover.open {
                    walk(&popover.content, out);
                }
            },
            _ => {},
        }
    }
    let mut out = Vec::new();
    walk(ws.slot(plugin).unwrap().view().unwrap(), &mut out);
    out.join(" | ")
}

pub(super) fn state(ws: &Workspace, plugin: &str, key: &str) -> Option<Data> {
    let state = ws.slot(plugin).unwrap().state().unwrap().unwrap();
    state.get(key).cloned()
}

/// The messages sent to the provider `to` since the last look.
pub(super) fn sent(ws: &mut Workspace, to: &str) -> Vec<Data> {
    (ws.take_outbox().into_iter())
        .filter(|(provider, ..)| provider == to)
        .map(|(_, _, msg)| msg)
        .collect()
}

/// Simple says it shows `chat`.
fn show(ws: &mut Workspace, chat: Option<&str>) {
    let value = json!({ "current": chat, "titles": {}, "heard": 0 });
    ws.send(SHELL, "topic:simple/chats", data(value));
    fine(ws);
}

#[test]
fn notes_are_kept_by_chat_and_by_project() {
    let (_user, mut ws) = simple("notes");
    show(&mut ws, Some("a"));
    tell(
        &mut ws,
        "notes",
        "notes",
        json!({ "write": "chat:a", "value": "milk" }),
    );
    show(&mut ws, Some("b"));
    assert!(words(&ws, "notes").contains("This chat"));
    let notes = state(&ws, "notes", "notes").unwrap();
    assert_eq!(notes.get("chat:a"), Some(&"milk".into()));

    let (_user, mut ws) = starter("notes");
    host(
        &mut ws,
        "docs",
        json!({ "available": true, "root": "/code/one" }),
    );
    assert!(words(&ws, "notes").contains("This project"));
}

#[test]
fn a_checklist_belongs_to_its_chat() {
    let (_user, mut ws) = simple("checklist");
    assert!(words(&ws, "checklist").contains("No chat yet"));
    show(&mut ws, Some("a"));
    for text in ["book the train", "  ", "pack"] {
        tell(
            &mut ws,
            "checklist",
            "checklist",
            json!({ "add": true, "value": text }),
        );
    }
    tell(&mut ws, "checklist", "checklist", json!({ "toggle": 1 }));
    // What is left comes first.
    let drawn = words(&ws, "checklist");
    assert!(
        drawn.contains("pack | book the train | 1 of 2 done"),
        "{drawn}"
    );
    show(&mut ws, Some("b"));
    assert!(words(&ws, "checklist").contains("Nothing to do"));
    show(&mut ws, Some("a"));
    tell(&mut ws, "checklist", "checklist", json!({ "clear": true }));
    assert!(words(&ws, "checklist").contains("0 of 1 done"));
}

#[test]
fn a_focus_timer_works_then_rests() {
    for (_user, mut ws) in [simple("focus-timer"), starter("focus-timer")] {
        host(
            &mut ws,
            "clock",
            json!({ "today": "2026-12-22", "day": 20809 }),
        );
        tell(&mut ws, "focus-timer", "focus-timer", json!("start"));
        let asked = sent(&mut ws, "clock");
        assert_eq!(asked, [data(json!({ "start": "focus", "seconds": 1500 }))]);
        let clock = "provider:clock";
        let left = json!({ "clock": "focus", "left": 1440, "ends": 1_800_000_000 });
        tell(&mut ws, clock, "focus-timer", left);
        assert!(words(&ws, "focus-timer").contains("24 min"));

        // A pause is to the second, and starts from there.
        tell(&mut ws, "focus-timer", "focus-timer", json!("pause"));
        tell(
            &mut ws,
            clock,
            "focus-timer",
            json!({ "clock": "focus", "stopped": true, "left": 1401 }),
        );
        ws.take_outbox();
        tell(&mut ws, "focus-timer", "focus-timer", json!("start"));
        let asked = sent(&mut ws, "clock");
        assert_eq!(asked, [data(json!({ "start": "focus", "seconds": 1401 }))]);

        ws.take_requests();
        tell(
            &mut ws,
            clock,
            "focus-timer",
            json!({ "clock": "focus", "done": true }),
        );
        let told = ws.take_requests();
        assert!(
            told.iter()
                .any(|(_, request)| matches!(request, Request::Notify(_))),
            "{told:?}"
        );
        assert!(words(&ws, "focus-timer").contains("Break"));
        assert_eq!(
            state(&ws, "focus-timer", "finished"),
            Some(Data::Integer(1))
        );
        host(
            &mut ws,
            "clock",
            json!({ "today": "2026-12-23", "day": 20810 }),
        );
        assert_eq!(
            state(&ws, "focus-timer", "finished"),
            Some(Data::Integer(0))
        );
    }
}

#[test]
fn a_countdown_shows_the_nearest_day_to_come() {
    let (_user, mut ws) = simple("countdown");
    // An app without a clock shows nothing.
    assert_eq!(words(&ws, "countdown"), "");
    host(
        &mut ws,
        "clock",
        json!({ "today": "2026-12-22", "day": 20809 }),
    );
    for (title, day) in [("Lisbon", "20823"), ("Demo", "20810"), ("Party", "20800")] {
        tell(
            &mut ws,
            "countdown",
            "countdown",
            json!({ "titled": true, "value": title }),
        );
        tell(&mut ws, "countdown", "countdown", json!({ "select": day }));
        tell(&mut ws, "countdown", "countdown", json!("add"));
    }
    assert_eq!(words(&ws, "countdown"), "Demo tomorrow");
    tell(&mut ws, "countdown", "countdown", json!("toggle"));
    let drawn = words(&ws, "countdown");
    assert!(
        drawn.contains("Lisbon | Jan 5, 2027 | in 14 days"),
        "{drawn}"
    );
    assert!(
        drawn.contains("Party | Dec 13, 2026 | 9 days ago"),
        "{drawn}"
    );
    // Midnight, twice.
    host(
        &mut ws,
        "clock",
        json!({ "today": "2026-12-24", "day": 20811 }),
    );
    assert!(words(&ws, "countdown").starts_with("Lisbon in 12 days"));
    // Its calendar: December, then January of the next year.
    tell(&mut ws, "countdown", "countdown", json!("pick"));
    assert!(words(&ws, "countdown").contains("December 2026"));
    tell(&mut ws, "countdown", "countdown", json!("next"));
    assert!(words(&ws, "countdown").contains("January 2027"));
}

/// What the plugin asked `app:awake`: the screen's state, or nothing to let go.
fn holds(ws: &mut Workspace) -> Vec<Option<bool>> {
    (ws.take_requests().into_iter())
        .filter_map(|(_, request)| match request {
            Request::Awake(crate::Awake::Hold { display, .. }) => Some(Some(display)),
            Request::Awake(crate::Awake::Release) => Some(None),
            _ => None,
        })
        .collect()
}

#[test]
fn caffeine_holds_until_told_until_chats_finish_or_for_a_time() {
    let (_user, mut ws) = simple("caffeine");
    assert_eq!(holds(&mut ws), []);
    let cup = |ws: &mut Workspace, msg: Value| tell(ws, "caffeine", "caffeine", msg);
    let chat = |ws: &mut Workspace, status: &str, turn: Option<&str>, waiting: bool| {
        let view = turn.map(|status| json!({ "status": status }));
        let chat = json!({ "id": "a", "owner": "shell", "status": status, "waiting": waiting, "view": view });
        host(ws, "chat", json!({ "available": true, "chats": [chat] }));
    };

    // A click, and another; the screen may sleep if the user says so.
    cup(&mut ws, json!("toggle"));
    cup(&mut ws, json!({ "pick": "screen" }));
    cup(&mut ws, json!("toggle"));
    assert_eq!(holds(&mut ws), [Some(true), Some(false), None]);
    cup(&mut ws, json!({ "pick": "screen" }));

    // Nothing works, so there is nothing to wait for.
    cup(&mut ws, json!({ "pick": "chats" }));
    assert_eq!(holds(&mut ws), []);
    chat(&mut ws, "live", Some("working"), false);
    cup(&mut ws, json!({ "pick": "chats" }));
    assert_eq!(holds(&mut ws), [Some(true)]);
    // One connecting again likely still works.
    chat(&mut ws, "reconnecting", None, false);
    assert_eq!(holds(&mut ws), []);
    chat(&mut ws, "live", Some("working"), true);
    assert_eq!(holds(&mut ws), [None], "one that asks waits for the user");
    // Too much to share at once leaves out what a chat shows, not that it asks.
    chat(&mut ws, "live", Some("working"), false);
    cup(&mut ws, json!({ "pick": "chats" }));
    chat(&mut ws, "live", None, false);
    assert_eq!(holds(&mut ws), [Some(true)]);
    chat(&mut ws, "live", None, true);
    assert_eq!(holds(&mut ws), [None]);

    // A click's hold outlasts the chats.
    chat(&mut ws, "live", Some("working"), false);
    cup(&mut ws, json!("toggle"));
    chat(&mut ws, "live", Some("idle"), false);
    assert_eq!(holds(&mut ws), [Some(true)]);

    sent(&mut ws, "clock");
    cup(&mut ws, json!({ "minutes": 60 }));
    assert_eq!(sent(&mut ws, "clock"), [data(
        json!({ "start": "caffeine-1", "seconds": 3600 })
    )]);
    let clock = "provider:clock";
    let left = json!({ "clock": "caffeine-1", "left": 2400, "ends": 1_800_000_000 });
    tell(&mut ws, clock, "caffeine", left);
    assert_eq!(words(&ws, "caffeine"), "40 min");
    holds(&mut ws);
    let done = |run: u32| json!({ "clock": format!("caffeine-{run}"), "done": true });
    // One picked as the last ended: its end is not the new one's.
    cup(&mut ws, json!({ "minutes": 30 }));
    assert_eq!(sent(&mut ws, "clock"), [
        data(json!({ "stop": "caffeine-1" })),
        data(json!({ "start": "caffeine-2", "seconds": 1800 })),
    ]);
    holds(&mut ws);
    tell(&mut ws, clock, "caffeine", done(1));
    assert_eq!(holds(&mut ws), []);
    assert_eq!(words(&ws, "caffeine"), "30 min");
    tell(&mut ws, clock, "caffeine", done(2));
    assert_eq!(holds(&mut ws), [None]);
    // A timer that ends late does not end the next hold.
    cup(&mut ws, json!("toggle"));
    tell(&mut ws, clock, "caffeine", done(2));
    assert_eq!(holds(&mut ws), [Some(true)]);
}

#[test]
fn memory_usage_shows_the_total_and_what_it_is_made_of() {
    let (_user, mut ws) = simple("memory-usage");
    let looks = |ws: &mut Workspace| sent(ws, "footprint");
    assert_eq!(
        words(&ws, "memory-usage"),
        "",
        "nothing before the first look"
    );
    let shell =
        json!({ "topic": "simple/chats", "value": { "titles": { "a": "Trip to Lisbon" } } });
    tell(&mut ws, SHELL, "memory-usage", shell);
    let chat =
        |id: &str, cwd: &str| json!({ "id": id, "owner": "shell", "cwd": cwd, "status": "live" });
    host(
        &mut ws,
        "chat",
        json!({ "available": true, "chats": [chat("a", "/w/1"), chat("b", "/w/2"), chat("i", "/simple/ideas")] }),
    );
    let of = |cwd: &str, memory: u32| json!({ "cwd": cwd, "memory": memory, "processes": 3 });
    host(
        &mut ws,
        "footprint",
        json!({
            "available": true, "total": 1536, "app": 300, "helpers": 36, "helper_count": 2,
            "chats": [of("/w/1", 200), of("/w/2", 900), of("/w/3", 60), of("/simple/ideas", 40)],
        }),
    );
    assert_eq!(words(&ws, "memory-usage"), "1.5 GB");

    // Open, it looks often and names each chat, the largest first.
    looks(&mut ws);
    tell(&mut ws, "memory-usage", "memory-usage", json!("toggle"));
    assert_eq!(looks(&mut ws), [data(json!("watch"))]);
    assert_eq!(
        words(&ws, "memory-usage"),
        "1.5 GB | Memory | 1.5 GB | Simple | 300 MB | Helpers | 36 MB | Chats \
         | Untitled chat | 900 MB | Trip to Lisbon | 200 MB | Ready for a new chat | 60 MB \
         | Finding ideas for Home | 40 MB"
    );
    // Another window said "rest": this one, still open, asks again.
    let resting = json!({
        "available": true, "watching": false, "total": 300, "app": 300, "helpers": 0,
        "helper_count": 0, "chats": [],
    });
    host(&mut ws, "footprint", resting.clone());
    assert_eq!(looks(&mut ws), [data(json!("watch"))]);

    // Two in one project: neither takes the other's name.
    host(
        &mut ws,
        "chat",
        json!({ "available": true, "chats": [chat("a", "/code/site"), chat("b", "/code/site")] }),
    );
    host(
        &mut ws,
        "footprint",
        json!({
            "available": true, "total": 600, "app": 300, "helpers": 0, "helper_count": 0,
            "chats": [of("/code/site", 200), of("/code/site", 100)],
        }),
    );
    assert_eq!(
        words(&ws, "memory-usage"),
        "600 MB | Memory | 600 MB | Simple | 300 MB | Chats \
         | A chat in site | 200 MB | A chat in site | 100 MB"
    );
    tell(&mut ws, "memory-usage", "memory-usage", json!("close"));
    assert_eq!(looks(&mut ws), [data(json!("rest"))]);
    host(&mut ws, "footprint", resting);
    assert_eq!(looks(&mut ws), [], "closed, it asks for nothing");

    host(
        &mut ws,
        "footprint",
        json!({ "available": false, "reason": "no ps", "chats": [] }),
    );
    assert_eq!(words(&ws, "memory-usage"), "");
}

fn pull(number: u32, author: &str, reviewers: &[&str]) -> Value {
    json!({
        "number": number, "title": format!("Change {number}"), "state": "open", "draft": false,
        "url": format!("https://github.com/o/r/pull/{number}"), "branch": "b", "base": "main",
        "author": { "login": author }, "review_decision": "review_required",
        "reviewers": reviewers, "mergeable": "mergeable", "merge_state": "blocked", "tone": "waiting",
        "checks": { "total": 2, "passed": 1, "failed": 1, "pending": 0, "skipped": 0 },
    })
}

#[test]
fn a_review_queue_lists_what_was_asked_of_you_then_yours() {
    let (_user, mut ws) = starter("review-queue");
    let auth = |status: &str| json!({ "status": status });
    host(
        &mut ws,
        "github",
        json!({ "available": false, "auth": auth("signed_out") }),
    );
    assert!(words(&ws, "review-queue").contains("Sign in"));
    let github = |prs: Vec<Value>| json!({ "available": true, "auth": auth("signed_in"), "viewer": { "login": "me" }, "prs": prs });
    let prs = vec![
        pull(1, "sam", &["ada"]),
        pull(2, "sam", &["me"]),
        pull(3, "me", &["sam"]),
    ];
    host(&mut ws, "github", github(prs));
    let drawn = words(&ws, "review-queue");
    assert!(!drawn.contains("Change 1"), "{drawn}");
    let place = |text: &str| {
        drawn
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {drawn}"))
    };
    assert!(place("Change 2") < place("Yours") && place("Yours") < place("Change 3"));
    host(&mut ws, "github", github(vec![]));
    assert!(words(&ws, "review-queue").contains("Nothing waits for you"));
}

fn file(ws: &mut Workspace, path: &str, text: &str) {
    file_of(ws, "/code/one", path, text);
}

/// The answer to a read asked for the project `root`.
fn file_of(ws: &mut Workspace, root: &str, path: &str, text: &str) {
    let answer = json!({ "reply": root, "action": "read", "ok": true, "path": path, "text": text });
    tell(ws, "provider:docs", "tasks", answer);
}

const JUSTFILE: &str = "#!/usr/bin/env just
set shell := [\"bash\", \"-c\"]
version := \"1\"

# Run every check
ci: lint test
    cargo test

lint dir=\"a b\" *args:
    x: y
needs name:
[private]
hidden:
_quiet:
";

#[test]
fn tasks_reads_a_projects_commands_and_runs_only_those() {
    let (_user, mut ws) = starter("tasks");
    host(
        &mut ws,
        "docs",
        json!({ "available": true, "root": "/code/one" }),
    );
    let asked = sent(&mut ws, "docs");
    assert!(
        asked
            .iter()
            .any(|msg| msg.get("read") == Some(&"justfile".into())),
        "{asked:?}"
    );
    file(&mut ws, "justfile", JUSTFILE);
    file(
        &mut ws,
        "package.json",
        r#"{ "name": "x", "packageManager": "pnpm@9.1.0", "config": { "scripts": "no" },
            "scripts": { "dev": "vite --define '{\"a\": 1}'", "build:web": "vite build", "bad; rm": "x" },
            "dependencies": { "react": "19" } }"#,
    );
    file(
        &mut ws,
        "Makefile",
        "CC := gcc\n.PHONY: all\nall: a.o ## Build it\n\tcc\na.o: a.c\n%.o: %.c\n",
    );
    let drawn = words(&ws, "tasks");
    for there in [
        "ci | Run every check",
        "lint",
        "pnpm",
        "build:web | vite build",
        "all | Build it",
    ] {
        assert!(drawn.contains(there), "{there}: {drawn}");
    }
    for not in [
        "needs", "hidden", "_quiet", "version", "shell", "bad", "react", "CC", "PHONY", "%",
    ] {
        assert!(!drawn.contains(not), "{not}: {drawn}");
    }

    ws.take_outbox();
    tell(
        &mut ws,
        "tasks",
        "tasks",
        json!({ "run": "build:web", "kind": "package" }),
    );
    let line = "pnpm run build:web";
    let asked = sent(&mut ws, "shell");
    assert_eq!(asked, [data(
        json!({ "run": line, "cwd": "/code/one", "id": line })
    )]);
    // Only what it read, whoever asks.
    tell(
        &mut ws,
        "tasks",
        "tasks",
        json!({ "run": "rm -rf /", "kind": "just" }),
    );
    assert_eq!(sent(&mut ws, "shell"), []);

    let run = json!({ "id": "1", "owner": "tasks", "command": line, "cwd": "/code/one", "status": "failed", "text": "no vite" });
    host(
        &mut ws,
        "shell",
        json!({ "available": true, "runs": [run] }),
    );
    assert!(words(&ws, "tasks").contains("no vite"));

    // Another project starts over.
    host(
        &mut ws,
        "docs",
        json!({ "available": true, "root": "/code/two" }),
    );
    assert!(words(&ws, "tasks").contains("No tasks"));
    let asked = sent(&mut ws, "docs");
    assert!(!asked.is_empty());
    for msg in asked {
        assert_eq!(msg.get("root"), Some(&"/code/two".into()), "{msg:?}");
    }
    // An answer still on its way from the first is not the second's.
    file(&mut ws, "justfile", JUSTFILE);
    assert!(words(&ws, "tasks").contains("No tasks"));
    file_of(&mut ws, "/code/two", "justfile", "deploy:\n");
    assert!(words(&ws, "tasks").contains("deploy"));
}

#[test]
fn tasks_reloads_a_file_deleted_and_recreated() {
    let (_user, mut ws) = starter("tasks");
    host(
        &mut ws,
        "docs",
        json!({ "available": true, "root": "/code/one" }),
    );
    ws.take_outbox();
    file(
        &mut ws,
        "package.json",
        r#"{ "scripts": { "dev": "vite" } }"#,
    );
    assert!(words(&ws, "tasks").contains("dev | vite"));

    // Deleting the file clears its commands; the failed read leaves no path held.
    tell(
        &mut ws,
        "provider:docs",
        "tasks",
        json!({ "changed": "package.json", "missing": true }),
    );
    assert!(
        sent(&mut ws, "docs")
            .iter()
            .any(|msg| msg.get("read") == Some(&"package.json".into()))
    );
    tell(
        &mut ws,
        "provider:docs",
        "tasks",
        json!({ "reply": "/code/one", "action": "read", "ok": false, "path": "package.json" }),
    );
    assert!(words(&ws, "tasks").contains("No tasks"));

    // Recreating it triggers a read again and brings its commands back.
    tell(
        &mut ws,
        "provider:docs",
        "tasks",
        json!({ "changed": "package.json", "version": "2:30" }),
    );
    assert!(
        sent(&mut ws, "docs")
            .iter()
            .any(|msg| msg.get("read") == Some(&"package.json".into()))
    );
    file(
        &mut ws,
        "package.json",
        r#"{ "scripts": { "dev": "vite", "check": "tsc" } }"#,
    );
    assert!(words(&ws, "tasks").contains("check | tsc"));

    // A lower-precedence alias changing while `justfile` is held does not re-read,
    // while recreating a higher-precedence file over `.justfile` does.
    file(&mut ws, "justfile", "ci:\n");
    ws.take_outbox();
    tell(
        &mut ws,
        "provider:docs",
        "tasks",
        json!({ "changed": "Justfile", "version": "3:10" }),
    );
    assert!(sent(&mut ws, "docs").is_empty());

    tell(
        &mut ws,
        "provider:docs",
        "tasks",
        json!({ "changed": "justfile", "missing": true }),
    );
    ws.take_outbox();
    file(&mut ws, ".justfile", "fallback:\n");
    assert!(words(&ws, "tasks").contains("fallback"));

    tell(
        &mut ws,
        "provider:docs",
        "tasks",
        json!({ "changed": "justfile", "version": "4:12" }),
    );
    assert!(
        sent(&mut ws, "docs")
            .iter()
            .any(|msg| msg.get("read") == Some(&"justfile".into()))
    );
    file(&mut ws, "justfile", "primary:\n");
    let drawn = words(&ws, "tasks");
    assert!(
        drawn.contains("primary") && !drawn.contains("fallback"),
        "{drawn}"
    );
}

#[test]
fn tasks_clears_held_file_on_failed_read() {
    let (_user, mut ws) = starter("tasks");
    host(
        &mut ws,
        "docs",
        json!({ "available": true, "root": "/code/one" }),
    );
    ws.take_outbox();
    file(&mut ws, "justfile", "primary:\n");
    assert!(words(&ws, "tasks").contains("primary"));

    // A failed read for another path leaves the held file intact.
    tell(
        &mut ws,
        "provider:docs",
        "tasks",
        json!({ "reply": "/code/one", "action": "read", "ok": false, "path": ".justfile" }),
    );
    assert!(words(&ws, "tasks").contains("primary"));

    // A failed read for the held path (with no prior `missing` event) clears both
    // its tasks and its held path, allowing lower-precedence files to reload.
    tell(
        &mut ws,
        "provider:docs",
        "tasks",
        json!({ "reply": "/code/one", "action": "read", "ok": false, "path": "justfile" }),
    );
    assert!(words(&ws, "tasks").contains("No tasks"));

    ws.take_outbox();
    tell(
        &mut ws,
        "provider:docs",
        "tasks",
        json!({ "changed": ".justfile", "version": "2:10" }),
    );
    assert!(
        sent(&mut ws, "docs")
            .iter()
            .any(|msg| msg.get("read") == Some(&".justfile".into()))
    );
    file(&mut ws, ".justfile", "fallback:\n");
    assert!(words(&ws, "tasks").contains("fallback"));
}

#[test]
fn no_other_mod_presses_a_tasks_button() {
    let (_user, mut ws) = starter("tasks");
    host(
        &mut ws,
        "docs",
        json!({ "available": true, "root": "/code/one" }),
    );
    file(&mut ws, "justfile", "ci:\n");
    ws.take_outbox();
    ws.send(
        "explorer",
        "tasks",
        data(json!({ "run": "ci", "kind": "just" })),
    );
    assert_eq!(sent(&mut ws, "shell"), []);
}

#[test]
fn weather_shows_a_place_and_its_week() {
    let (_user, mut ws) = simple("weather");
    host(
        &mut ws,
        "weather",
        json!({ "places": [], "searching": false }),
    );
    assert!(words(&ws, "weather").contains("Pick a place"));
    let sample =
        include_str!("../../../../examples/plugins/weather/providers/weather/published.json");
    host(&mut ws, "weather", serde_json::from_str(sample).unwrap());
    let drawn = words(&ws, "weather");
    assert!(
        drawn.contains("Lisbon | Partly cloudy · 10° to 17°"),
        "{drawn}"
    );
    tell(&mut ws, "weather", "weather", json!({ "open": 2_267_057 }));
    tell(&mut ws, "weather", "weather", json!({ "unit": "f" }));
    let drawn = words(&ws, "weather");
    // 2026-12-23 is a Wednesday.
    assert!(drawn.contains("Wed | 80% | 52° | 60°"), "{drawn}");
}

#[test]
fn a_plugins_settings_change_the_plugin() {
    let (_user, mut ws) = simple("focus-timer");
    let page = "focus-timer-settings";
    host(
        &mut ws,
        "clock",
        json!({ "today": "2026-12-22", "day": 20809 }),
    );
    tell(
        &mut ws,
        page,
        page,
        json!({ "length": "work", "value": 40 }),
    );
    tell(&mut ws, "focus-timer", "focus-timer", json!("start"));
    let asked = sent(&mut ws, "clock");
    assert_eq!(asked, [data(json!({ "start": "focus", "seconds": 2400 }))]);
    // The time that runs is left as it is; what is no length changes nothing.
    for value in [json!(50), json!("soon"), json!(-1)] {
        tell(
            &mut ws,
            page,
            page,
            json!({ "length": "work", "value": value }),
        );
    }
    assert_eq!(state(&ws, "focus-timer", "left"), Some(Data::Integer(2400)));
    assert_eq!(state(&ws, page, "work"), Some(Data::Integer(50)));
    // And told as the time it was, not as the new length.
    ws.take_requests();
    tell(
        &mut ws,
        "provider:clock",
        "focus-timer",
        json!({ "clock": "focus", "done": true }),
    );
    let told = format!("{:?}", ws.take_requests());
    assert!(told.contains("40 minutes of focus done."), "{told}");

    let (_user, mut ws) = simple("weather");
    let page = "weather-settings";
    let sample =
        include_str!("../../../../examples/plugins/weather/providers/weather/published.json");
    host(&mut ws, "weather", serde_json::from_str(sample).unwrap());
    assert!(words(&ws, page).contains("Lisbon | Lisbon District, Portugal"));
    tell(&mut ws, page, page, json!({ "unit": "f" }));
    assert!(words(&ws, "weather").contains("50° to 63°"));
    assert_eq!(state(&ws, page, "fahrenheit"), Some(Data::Bool(true)));
    ws.take_outbox();
    tell(&mut ws, page, page, json!({ "remove": 2_267_057 }));
    assert_eq!(sent(&mut ws, "weather"), [data(
        json!({ "remove": 2_267_057 })
    )]);
}

#[test]
fn usage_takes_the_look_its_settings_pick_in_both_apps() {
    let service = |id: &str, name: &str, used: f64, severity: &str| {
        json!({
            "id": id, "name": name, "used": used, "severity": severity, "stale": false,
            "windows": [{ "title": "5-hour", "label": format!("5h {}%", (used * 100.) as u32),
                "used": used, "left": 1. - used, "resets_in": "1h 20m" }],
            "balances": [], "sections": [],
        })
    };
    let usage = json!({
        "host": "local", "busy": false, "age": 0, "headline": ["codex", "claude"],
        "providers": [service("claude", "Claude", 0.42, "normal"), service("codex", "Codex", 0.88, "warning")],
    });
    for (_user, mut ws) in [simple("usage"), starter("usage")] {
        let page = "usage-settings";
        host(&mut ws, "usage", usage.clone());
        assert!(words(&ws, "usage").contains("5h 42%"));
        tell(&mut ws, page, page, json!({ "select": "quiet" }));
        assert_eq!(state(&ws, "usage", "look"), Some("quiet".into()));
        // The page hears it back from the mod, which keeps it.
        assert_eq!(state(&ws, page, "look"), Some("quiet".into()));
        let drawn = words(&ws, "usage");
        assert!(drawn.contains("Codex 88% · resets 1h 20m"), "{drawn}");
        assert!(!drawn.contains("Claude"), "{drawn}");
    }
}
