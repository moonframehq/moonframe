//! What Simple's window of every chat (`apps/simple`) costs together with
//! this provider: a timing, over chats that are made up.

use {
    super::*,
    moonframe_core::{Roots, Workspace},
    moonframe_providers::{Handle, from_json},
};

const CHATS: &str = "window-1/chats-window#c";
/// Chats of another app, and the letters in each.
const OTHERS: usize = 3000;
const EACH: usize = 128 << 10;
/// Simple's own that have the word: more than the window holds.
const OWN: usize = 4600;

/// The window, searching all days for a word that only Simple's own have.
fn window(user: &Path) -> Workspace {
    write(
        user,
        "main.luau",
        "return mod { view = function() return ui.mount \"window-1\" end }",
        0,
    );
    write(
        user,
        "mods/window-1/main.luau",
        r#"local chats_window = use "chats-window"
return mod { view = function() return chats_window { id = "c", days = 0, words = "harbor" } end }"#,
        0,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = [
        root.join("app"),
        root.join("examples/projects"),
        root.join("examples/plugins/past-chats"),
        root.join("apps/simple"),
        user.to_owned(),
    ];
    let mut ws = Workspace::open(Roots::new(roots), false);
    let chat = json!({ "available": true, "chats": [], "history": { "revision": 1 },
        "list_only_mods": ["window-*"] });
    ws.set_host("chat", from_json(&chat).unwrap());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws
}

/// A page of Simple's own chats, each newer than any of the other app's.
fn own_page(ask: &Value) -> Value {
    let first: usize = ask["after"].as_str().map_or(0, |at| at.parse().unwrap());
    let now = chrono::Utc::now().timestamp_millis();
    let last = (first + 200).min(OWN);
    let rows: Vec<_> = (first..last)
        .map(|n| {
            json!({ "chat": format!("c{n}"), "title": format!("Plan a trip {n}"), "cwd": "/",
                "at": "2026-12-23T09:00:00", "updated": now - 1000 * n as i64,
                "before": "We could stay a night or two by the ", "found": "harbor",
                "after": " and walk from there to the old town in the morning." })
        })
        .collect();
    json!({ "ok": true, "reply": ask["id"], "today": "2026-12-24", "hits": rows,
        "next": (last < OWN).then(|| last.to_string()) })
}

/// From the question to the provider's last answer, and the files it read.
fn search(home: &Path) -> (Duration, u64) {
    let user = tempfile::tempdir().unwrap();
    let mut ws = window(user.path());
    let (seen, events) = watch();
    let settings = json!({ "components": ["window-*/chats-window"] });
    let host = Handle::new(
        "past",
        Path::new("."),
        from_json(&settings).unwrap(),
        events,
    );
    let mut past = Past::default();
    past.home = Some(home.to_owned());
    past.start(&host).unwrap();
    let started = Instant::now();
    let (mut looked, mut took, mut ended) = (0, Duration::ZERO, false);
    // Once it ended, a while more for an answer that was on its way.
    while !ended || started.elapsed() < took + Duration::from_millis(300) {
        assert!(started.elapsed() < Duration::from_secs(60), "it never ends");
        for (to, from, message) in ws.take_outbox() {
            if from == CHATS && to == "past" {
                ended |= message.get("stop").is_some();
                took = started.elapsed();
                past.receive(&host, &from, message);
            } else if from == CHATS && to == "chat" {
                let page = own_page(&to_json(&message));
                ws.send("provider:chat", CHATS, from_json(&page).unwrap());
            }
        }
        for event in std::mem::take(&mut *seen.lock().unwrap()) {
            let Event::Sent { to, msg, .. } = event else {
                continue;
            };
            if let Some(so_far) = msg.get("looked").and_then(Data::as_f64) {
                looked = so_far as u64;
                took = started.elapsed();
                ended |= msg.get("done") == Some(&true.into());
            }
            ws.send("provider:past", &to, msg);
        }
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        thread::sleep(Duration::from_millis(1));
    }
    (took, looked)
}

/// `cargo test --release -p moonframe-past full_window_search -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn full_window_search() {
    let home = tempfile::tempdir().unwrap();
    let line = |role: &str, text: &str| {
        json!({ "type": role, "cwd": "/notes", "message": { "content": [{ "type": "text", "text": text }] } })
            .to_string()
            + "\n"
    };
    let said = line("assistant", &"The build is green again. ".repeat(40));
    let chat = line("user", "Fix the build") + &said.repeat(EACH / said.len());
    for n in 0..OTHERS {
        let path = format!(".claude/projects/-notes/s-{n}.jsonl");
        write(home.path(), &path, &chat, 60 * 24 + n as u64);
    }
    // The first fills the disk's cache and is left out.
    search(home.path());
    let mut runs: Vec<_> = (0..7).map(|_| search(home.path())).collect();
    runs.sort_unstable();
    let (fastest, middle, slowest) = (runs[0], runs[3], runs[6]);
    println!("{OTHERS} chats, fastest {fastest:?}, middle {middle:?}, slowest {slowest:?}");
}

/// A year of chats, had in ten repositories and their worktrees.
fn year() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    for n in 0..2000 {
        let repo = home.path().join(format!("code/repo-{}", n % 10));
        fs::create_dir_all(repo.join(".git")).unwrap();
        let user = |text: &str| {
            json!({ "type": "user", "cwd": repo, "message": { "content": text } }).to_string()
                + "\n"
        };
        let answer = "The build is green again. ".repeat(40);
        let answer = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": answer }] } }).to_string() + "\n";
        let chat = user("Fix the build") + &answer.repeat(100) + &user("I prefer short answers");
        write(
            home.path(),
            &format!(".claude/projects/-x/s-{n}.jsonl"),
            &chat,
            60 + n,
        );
    }
    home
}

/// The fastest and the middle of seven rounds, after one that fills the
/// disk's cache.
fn timed(name: &str, mut look: impl FnMut()) {
    look();
    let mut runs: Vec<_> = (0..7)
        .map(|_| {
            let started = Instant::now();
            look();
            started.elapsed()
        })
        .collect();
    runs.sort_unstable();
    println!("{name}: fastest {:?}, middle {:?}", runs[0], runs[3]);
}

/// What finding a year's chats costs, run by hand:
/// `cargo test --release -p moonframe-past year_ -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn year_find() {
    let home = year();
    timed("find", || {
        let mut list = list(home.path());
        let mut find = Find::new(&json!({ "days": 365 }), &list).unwrap();
        while !find.step(&mut list).done {}
    });
}

/// What telling their repositories, and gathering what was typed, costs.
#[test]
#[ignore = "a timing, run by hand"]
fn year_gather() {
    let home = year();
    timed("find with folders", || {
        let mut list = list(home.path());
        let mut find = Find::new(&json!({ "days": 365, "folders": true }), &list).unwrap();
        while !find.step(&mut list).done {}
    });
    let repos: Vec<_> = (0..10)
        .map(|n| home.path().join(format!("code/repo-{n}")))
        .collect();
    let ask = json!({ "gather": { "projects": repos, "apps": ["claude"] }, "days": 365 });
    timed("gather", || {
        let mut list = list(home.path());
        let mut gather = Gather::new(&ask, &list).unwrap();
        while !gather.step(&mut list).done {}
    });
}
