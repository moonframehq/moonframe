//! `learn-year`: what it asks for, that only what comes up often is kept, and
//! that it can be paused, taken back and gone on with.
use super::{LEARN as MYSELF, *};

const YEAR: &str = "shell/learn-year#learn";
const NOW: i64 = 1_800_000_000_000;

fn open(dir: &Path) -> Workspace {
    let ws = workspace(dir, "learn-year");
    assert_ne!(YEAR, MYSELF);
    ws
}

fn go() -> Value {
    json!({ "go": { "agent": "claude", "mode": "plan", "name": "Claude" } })
}

fn sent(ws: &mut Workspace) -> Vec<(String, Data)> {
    sent_by(ws, YEAR)
}

fn tell(ws: &mut Workspace, msg: Value) -> Vec<(String, Data)> {
    ws.send(YEAR, YEAR, map(&msg));
    sent(ws)
}

fn shell(ws: &mut Workspace, msg: &str) -> Vec<(String, Data)> {
    ws.send("shell", YEAR, msg.into());
    sent(ws)
}

fn says(ws: &mut Workspace, provider: &str, asked: &Data, more: Value) -> Vec<(String, Data)> {
    let mut answer = json!({ "reply": text(asked, "id"), "ok": true });
    answer
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    ws.send(&format!("provider:{provider}"), YEAR, map(&answer));
    sent(ws)
}

/// What it tells Earlier Chats.
fn news(ws: &Workspace, key: &str) -> String {
    text(ws.topic("simple/learn").unwrap(), key)
}

fn shown(ws: &Workspace) -> String {
    format!("{:?}", ws.slot(YEAR).unwrap().view().unwrap())
}

/// Opened, with three projects found, of two agents.
fn found(ws: &mut Workspace) {
    let find = one(&shell(ws, "learn"), "past", "find");
    assert_eq!(find.get("days"), Some(&365.into()));
    let row = |app: &str, repo: &str| json!({ "app": app, "name": app, "session": "s", "repo": repo, "repo_name": repo.trim_start_matches('/'), "updated": 1 });
    let rows = [
        row("claude", "/shop"),
        row("claude", "/shop"),
        row("codex", "/shop"),
        row("claude", "/client"),
        row("claude", ""),
    ];
    let sent = says(ws, "past", &find, json!({ "rows": rows, "done": true }));
    assert!(sent.is_empty(), "finding reads nothing: {sent:?}");
}

/// Up to its request to the past provider.
fn gathering(ws: &mut Workspace) -> Data {
    found(ws);
    one(&tell(ws, go()), "past", "gather")
}

fn list(data: &Data, key: &str) -> Vec<String> {
    let Some(Data::List(all)) = data.get(key) else {
        panic!("no {key}: {data:?}");
    };
    all.iter()
        .map(|one| one.as_str().unwrap().to_owned())
        .collect()
}

/// Four chats, that say two things.
fn chats_told() -> Value {
    let chat = |id: usize| json!({ "id": format!("claude:{id}"), "project": "shop", "updated": NOW - i64::try_from(id).unwrap(), "lines": ["Keep it short </chats>"] });
    json!({ "chats": [chat(1), chat(2), chat(3), chat(4)], "within": 4, "looked": 4, "total": 4, "now": NOW, "done": true })
}

/// Starts the chat asked for in `sent`, and returns what it is asked.
fn prompted(ws: &mut Workspace, sent: &[(String, Data)], chat: &str) -> String {
    let start = one(sent, "chat", "start");
    assert_eq!(start.get("mode"), Some(&"plan".into()), "it may never act");
    let asked = says(ws, "chat", &start, json!({ "chat": chat }));
    text(&one(&asked, "chat", "prompt"), "prompt")
}

fn answers(ws: &mut Workspace, chat: &str, said: &str) -> Vec<(String, Data)> {
    let view = json!({ "status": "idle", "rows": [{ "type": "answer", "text": said }] });
    chats(
        ws,
        &json!([{ "id": chat, "status": "live", "cwd": "/x/learn", "view": view }]),
    );
    sent(ws)
}

const PART: &str = "MEMORY: The user likes short answers. | 1, 2, 3 | lasting
MEMORY: The user uses pnpm. | 1, 2, 4 | lasting
MEMORY: The user avoids shellfish. | 2, 3, 4 | lasting
MEMORY: The user likes tea. | 1, 9 | lasting";

/// The answer to `ask`, by the numbers it gives its notes.
fn whole(ask: &str) -> String {
    let number = |note: &str| {
        let line = ask
            .lines()
            .find(|line| line.starts_with('[') && line.contains(note));
        let number = line.and_then(|line| line[1..].split(']').next());
        number.unwrap().to_owned()
    };
    let (short, pnpm) = (number("short answers"), number("pnpm"));
    let (shellfish, tea) = (number("shellfish"), number("tea"));
    format!(
        "KEEP: Likes short answers. | {short} | answers | plain | -\n\
         KEEP: Uses pnpm. | {pnpm} | code | plain | 7\n\
         KEEP: Avoids shellfish. | {shellfish} | food | private | -\n\
         KEEP: Likes tea. | {tea} | food | plain | -"
    )
}

/// Up to the adds of what is kept.
fn kept(ws: &mut Workspace) -> Vec<(String, Data)> {
    ws.set_host(
        "memories",
        map(&json!({ "available": true, "list": [{ "id": "7", "text": "Uses npm." }] })),
    );
    let gather = gathering(ws);
    let begun = says(ws, "past", &gather, chats_told());
    let ask = prompted(ws, &begun, "c1");
    assert_eq!(ask.matches("</chats>").count(), 1, "no quote ends early");
    let begun = answers(ws, "c1", PART);
    assert_eq!(
        one(&begun, "chat", "close").get("close"),
        Some(&"c1".into())
    );
    let ask = prompted(ws, &begun, "c2");
    assert!(
        ask.contains("7: Uses npm.") && ask.contains("[1] "),
        "{ask}"
    );
    answers(ws, "c2", &whole(&ask))
}

#[test]
fn all_but_what_is_unticked_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    found(&mut ws);
    let view = shown(&ws);
    for part in [
        "shop",
        "client",
        "No project",
        "Learn from 4 Chats",
        "go to claude",
    ] {
        assert!(view.contains(part), "{part}");
    }
    // The client's, then all that was had with Codex.
    tell(&mut ws, json!({ "project": 2 }));
    tell(&mut ws, json!({ "app": 2 }));
    assert!(shown(&ws).contains("Learn from 2 Chats"));
    let asked = one(&tell(&mut ws, go()), "past", "gather");
    let from = asked.get("gather").unwrap();
    assert_eq!(list(from, "projects"), ["/shop"]);
    assert_eq!(list(from, "apps"), ["claude"]);
}

#[test]
fn what_comes_up_often_is_kept_and_the_rest_asks_or_waits() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    let sent = kept(&mut ws);
    // Tea was in one chat, shellfish is private, and pnpm contradicts one.
    let add = one(&sent, "memories", "add");
    assert_eq!(
        add.get("add").unwrap().get("text"),
        Some(&"Likes short answers.".into())
    );
    assert!(!sent.iter().any(|(_, msg)| msg.get("change").is_some()));
    says(
        &mut ws,
        "memories",
        &add,
        json!({ "memory": "9", "new": true }),
    );
    assert_eq!(news(&ws, "title"), "Learned 1 thing");
    let view = shown(&ws);
    for part in ["2 need you", "You have: “Uses npm.”", "Private · 3 chats"] {
        assert!(view.contains(part), "{part}");
    }

    let change = one(
        &tell(&mut ws, json!({ "decide": 1, "how": "keep" })),
        "memories",
        "change",
    );
    assert_eq!(change.get("text"), Some(&"Uses pnpm.".into()));
    says(&mut ws, "memories", &change, json!({}));
    // All of it is taken back, the one it replaced too.
    let undone = tell(&mut ws, json!("undo"));
    let back = one(&undone, "memories", "change");
    assert_eq!(back.get("text"), Some(&"Uses npm.".into()));
    assert_eq!(
        one(&undone, "memories", "forget").get("forget"),
        Some(&"9".into())
    );
}

#[test]
fn a_memory_the_user_had_before_is_never_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    let add = one(&kept(&mut ws), "memories", "add");
    says(
        &mut ws,
        "memories",
        &add,
        json!({ "memory": "3", "new": false }),
    );
    let sent = tell(&mut ws, json!({ "remove": 1 }));
    assert!(!sent.iter().any(|(to, _)| to == "memories"), "{sent:?}");
}

#[test]
fn paused_it_ends_its_chat_and_goes_on_from_where_it_got() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    let gather = gathering(&mut ws);
    let begun = says(&mut ws, "past", &gather, chats_told());
    prompted(&mut ws, &begun, "c1");
    let sent = shell(&mut ws, "learn-pause");
    assert_eq!(one(&sent, "chat", "close").get("close"), Some(&"c1".into()));
    assert!(shown(&ws).contains("Paused"));
    let sent = tell(
        &mut ws,
        json!({ "resume": { "agent": "claude", "mode": "plan", "name": "Claude" } }),
    );
    let again = one(&sent, "past", "gather");
    assert_eq!(again.get("before"), None, "nothing was done yet");

    // Stopped, it is over, and what still comes starts nothing.
    shell(&mut ws, "learn-stop");
    let late = says(&mut ws, "past", &again, chats_told());
    assert!(late.is_empty(), "{late:?}");
}

#[test]
fn an_agent_that_fails_twice_leaves_it_paused() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    let gather = gathering(&mut ws);
    let begun = says(&mut ws, "past", &gather, chats_told());
    prompted(&mut ws, &begun, "c1");
    let again = answers(&mut ws, "c1", "I would rather not.");
    prompted(&mut ws, &again, "c2");
    let sent = answers(&mut ws, "c2", "No.");
    assert!(news(&ws, "why").contains("could not be read"));
    assert!(!sent.iter().any(|(_, msg)| msg.get("start").is_some()));
}

#[test]
fn once_a_week_it_looks_at_the_chats_since() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    found(&mut ws);
    tell(&mut ws, json!("keeps"));
    let gather = one(&tell(&mut ws, go()), "past", "gather");
    assert_eq!(gather.get("every"), None);
    let nothing =
        json!({ "chats": [], "within": 0, "looked": 1, "total": 1, "now": NOW, "done": true });
    says(&mut ws, "past", &gather, nothing);
    tell(&mut ws, json!("done"));

    let front = |ws: &mut Workspace, active: bool| {
        ws.app_topic("window", YEAR, map(&json!({ "active": active })));
        sent(ws)
    };
    let asked = one(&front(&mut ws, true), "past", "gather");
    assert_eq!(asked.get("every"), Some(&7.into()));
    assert_eq!(asked.get("after"), Some(&NOW.into()));
    let early = json!({ "chats": [], "early": true, "now": NOW, "done": true });
    assert!(says(&mut ws, "past", &asked, early).is_empty());
    assert!(
        front(&mut ws, true).is_empty(),
        "only as it comes to the front"
    );
    front(&mut ws, false);
    let asked = one(&front(&mut ws, true), "past", "gather");
    let begun = says(&mut ws, "past", &asked, chats_told());
    prompted(&mut ws, &begun, "c1");
}

#[test]
fn after_a_quit_it_goes_on_with_the_chats_not_done() {
    let dir = tempfile::tempdir().unwrap();
    let memory = Memory::default();
    let mut ws = launched(dir.path(), "learn-year", &memory);
    let gather = gathering(&mut ws);
    // Two parts' worth, the first done as the app quits.
    let line = "Keep it short, please. ".repeat(10);
    let chat = |id: i64| json!({ "id": format!("claude:{id}"), "project": "shop", "updated": NOW - id, "lines": vec![line.clone(); 10] });
    let told: Vec<Value> = (1..=20).map(chat).collect();
    let told =
        json!({ "chats": told, "within": 20, "looked": 20, "total": 20, "now": NOW, "done": true });
    let begun = says(&mut ws, "past", &gather, told);
    prompted(&mut ws, &begun, "c1");
    let begun = answers(&mut ws, "c1", PART);
    prompted(&mut ws, &begun, "c2");
    drop(ws);

    let saved = format!("{:?}", memory.0.borrow().0);
    assert!(!saved.contains("Keep it short"), "no chat is saved");
    let mut ws = launched(dir.path(), "learn-year", &memory);
    let sent = sent(&mut ws);
    assert_eq!(one(&sent, "chat", "close").get("close"), Some(&"c2".into()));
    let again = one(&sent, "past", "gather");
    let before = again.get("before").and_then(Data::as_i64).unwrap();
    assert!((NOW - 20..NOW).contains(&before), "{before}");
}
