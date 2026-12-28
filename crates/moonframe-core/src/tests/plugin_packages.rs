//! The plugins of `examples/plugins`, each in the apps it is for: the starter
//! app, Simple, or both. A plugin with a `tests/` folder is tested there
//! instead (`moonframe mod test`), which is where a new one's tests go.
use {
    super::*,
    crate::{AppLayer, Request, Roots},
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
