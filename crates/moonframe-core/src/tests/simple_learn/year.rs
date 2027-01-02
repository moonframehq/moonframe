//! `learn-year`: what it asks for, that only what comes up often is found, that
//! nothing is saved unasked, and that it can be paused and gone on with.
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
    finds(ws, &find);
}

fn finds(ws: &mut Workspace, find: &Data) {
    let row = |app: &str, repo: &str| json!({ "app": app, "name": app, "session": "s", "repo": repo, "repo_name": repo.trim_start_matches('/'), "updated": 1 });
    let rows = [
        row("claude", "/shop"),
        row("claude", "/shop"),
        row("codex", "/shop"),
        row("claude", "/client"),
        row("claude", ""),
    ];
    let sent = says(ws, "past", find, json!({ "rows": rows, "done": true }));
    assert!(sent.is_empty(), "finding reads nothing: {sent:?}");
}

/// Up to its request to the past provider.
fn gathering(ws: &mut Workspace) -> Data {
    found(ws);
    one(&tell(ws, go()), "past", "gather")
}

#[test]
fn switching_off_memories_closes_the_running_chat_even_with_a_user_copy() {
    let (_dir, mut ws) = simple_default_plugins::open_simple(&["memories"]);
    chats(&mut ws, &json!([]));
    let gather = gathering(&mut ws);
    let begun = says(&mut ws, "past", &gather, chats_told());
    prompted(&mut ws, &begun, "c1");
    let plugin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/memories");
    ws.set_roots(ws.roots().clone().granting(&plugin, Default::default()));
    assert!(ws.slot(YEAR).is_none());
    let messages = sent(&mut ws);
    assert_eq!(
        one(&messages, "chat", "close").get("close"),
        Some(&"c1".into())
    );
    assert!(!messages.iter().any(|(to, _)| to == "past"));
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

/// Up to what is found.
fn learned(ws: &mut Workspace) -> Vec<(String, Data)> {
    ws.set_host(
        "memories",
        map(
            &json!({ "available": true, "count": 1, "list": [{ "id": "7", "text": "Uses npm." }] }),
        ),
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
fn what_comes_up_often_is_kept_once_the_user_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    let sent = learned(&mut ws);
    assert!(
        !sent.iter().any(|(to, _)| to == "memories"),
        "nothing is saved unasked: {sent:?}"
    );
    // Tea was in one chat, shellfish is private, and pnpm contradicts one.
    assert_eq!(news(&ws, "title"), "Found 3 things to remember");
    let view = shown(&ws);
    for part in [
        "Keep 1",
        "2 to decide one by one",
        "You have: “Uses npm.”",
        "Private · 3 chats",
    ] {
        assert!(view.contains(part), "{part}");
    }
    assert!(!view.contains("tea") && !view.contains("could be compared"));

    let add = one(&tell(&mut ws, json!("keep")), "memories", "add");
    assert_eq!(
        add.get("add").unwrap().get("text"),
        Some(&"Likes short answers.".into())
    );
    // It can't be thrown away before it is known to be saved.
    tell(&mut ws, json!("done"));
    ws.send(
        "provider:memories",
        YEAR,
        map(&json!({ "reply": text(&add, "id"), "ok": false, "error": "Too full" })),
    );
    assert!(shown(&ws).contains("Too full"));
    let add = one(&tell(&mut ws, json!("keep")), "memories", "add");
    says(&mut ws, "memories", &add, json!({ "memory": "9" }));

    let change = one(&tell(&mut ws, json!({ "save": 1 })), "memories", "change");
    assert_eq!(change.get("text"), Some(&"Uses pnpm.".into()));
    says(&mut ws, "memories", &change, json!({}));
    assert!(tell(&mut ws, json!({ "drop": 2, "of": "asks" })).is_empty());
    assert!(shown(&ws).contains("Kept 2 memories"));
}

#[test]
fn what_is_left_out_or_discarded_is_never_saved() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    learned(&mut ws);
    tell(&mut ws, json!({ "drop": 1 }));
    assert!(tell(&mut ws, json!("keep")).is_empty());
    assert!(tell(&mut ws, json!("done")).is_empty());
    assert_eq!(news(&ws, "state"), "ran");
}

#[test]
fn it_says_so_when_some_memories_were_not_compared() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    let gather = gathering(&mut ws);
    let begun = says(&mut ws, "past", &gather, chats_told());
    prompted(&mut ws, &begun, "c1");
    ws.set_host(
        "memories",
        map(&json!({ "available": true, "count": 400, "list": [{ "id": "7", "text": "Uses npm." }] })),
    );
    let begun = answers(&mut ws, "c1", PART);
    let ask = prompted(&mut ws, &begun, "c2");
    answers(&mut ws, "c2", &whole(&ask));
    assert!(shown(&ws).contains("could be compared"));
}

/// The chat provider takes a prompt of 256 KB, and would refuse the same one
/// again however often it is tried.
#[test]
fn as_much_as_there_can_be_still_fits_in_a_prompt() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"local learn_data = use "learn-data"
return mod { init = function()
    local data: any = learn_data {}
    local long = string.rep("a", 500)
    local notes, known, refused = {}, {}, {}
    for n = 1, 380 do
        table.insert(notes, { text = long, chats = `a{n} b{n} c{n}`, seen = n, dated = false })
    end
    for n = 1, 300 do
        table.insert(known, { id = `m{n}`, text = long })
    end
    for n = 1, 100 do
        table.insert(refused, `{long} r{n}.`)
    end
    local ask, cut = data.merge(notes, known, refused)
    local answer = data.merged("NONE", notes, known, 1000)
    local _, few = data.merge(notes, { known[1] }, {})
    return {
        size = #ask, cut = cut, few = few,
        newest = string.find(ask, "\n[1] ", 1, true) ~= nil and notes[1].seen == 380,
        last_refused = string.find(ask, "r100.", 1, true) ~= nil,
        waiting = #answer.waiting,
    }
end, view = function() return ui.text "" end }"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let layers = [
        root.join("app"),
        root.join("examples/plugins/memories"),
        root.join("examples/projects"),
        root.join("apps/simple"),
        dir.path().to_owned(),
    ];
    let ws = Workspace::open(crate::Roots::new(layers), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let state = ws.slot("shell").unwrap().state().unwrap().unwrap();
    let size = state.get("size").and_then(Data::as_f64).unwrap();
    assert!(size > 200_000. && size < 250_000., "{size}");
    assert_eq!(state.get("cut"), Some(&true.into()), "it is to say so");
    assert_eq!(state.get("few"), Some(&false.into()));
    assert_eq!(state.get("newest"), Some(&true.into()));
    assert_eq!(state.get("last_refused"), Some(&true.into()));
    let waiting = state.get("waiting").and_then(Data::as_f64).unwrap();
    assert!(waiting > 100., "what had no room waits: {waiting}");
}

#[test]
fn a_save_cut_short_by_a_quit_can_be_asked_for_again() {
    let dir = tempfile::tempdir().unwrap();
    let memory = Memory::default();
    let mut ws = launched(dir.path(), "learn-year", &memory);
    learned(&mut ws);
    tell(&mut ws, json!("keep"));
    tell(&mut ws, json!({ "save": 1 }));
    drop(ws);
    let mut ws = launched(dir.path(), "learn-year", &memory);
    one(&tell(&mut ws, json!("keep")), "memories", "add");
    one(&tell(&mut ws, json!({ "save": 1 })), "memories", "change");
}

#[test]
fn what_waits_is_forgotten_once_its_project_is_unticked() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    found(&mut ws);
    tell(&mut ws, json!("keeps"));
    // Chats of another computer coming in leaves that ticked.
    let find = one(&tell(&mut ws, json!("computers-changed")), "past", "find");
    finds(&mut ws, &find);
    let gather = one(&tell(&mut ws, go()), "past", "gather");
    let begun = says(&mut ws, "past", &gather, chats_told());
    prompted(&mut ws, &begun, "c1");
    let begun = answers(&mut ws, "c1", PART);
    let ask = prompted(&mut ws, &begun, "c2");
    answers(&mut ws, "c2", &whole(&ask));
    // What is not decided yet holds the next look back.
    shell(&mut ws, "close");
    ws.app_topic("window", YEAR, map(&json!({ "active": true })));
    assert!(sent(&mut ws).is_empty());
    ws.app_topic("window", YEAR, map(&json!({ "active": false })));
    tell(&mut ws, json!("done"));

    // Tea waits, and short answers were refused, until the client is unticked.
    found(&mut ws);
    tell(&mut ws, json!({ "project": 2 }));
    let plan = json!({ "agent": "claude", "mode": "plan", "name": "Claude" });
    tell(&mut ws, json!({ "settle": plan }));
    ws.app_topic("window", YEAR, map(&json!({ "active": true })));
    let asked = one(&sent(&mut ws), "past", "gather");
    let begun = says(&mut ws, "past", &asked, chats_told());
    prompted(&mut ws, &begun, "c3");
    let begun = answers(&mut ws, "c3", "NONE");
    assert!(
        !begun.iter().any(|(_, msg)| msg.get("start").is_some()),
        "nothing is left to ask about: {begun:?}"
    );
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

/// The user may let new chats start with an agent that can't be asked unseen.
#[test]
fn an_agent_that_may_not_be_asked_pauses_it_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    let gather = gathering(&mut ws);
    let agents = |ws: &mut Workspace, default: &str, agents: Value| {
        let chat = json!({ "available": true, "default": default, "agents": agents, "chats": [] });
        ws.set_host("chat", map(&chat));
        sent(ws)
    };
    // Which are installed is not known yet, as just after launch.
    agents(&mut ws, "codex", json!([]));
    let waits = says(&mut ws, "past", &gather, chats_told());
    assert!(waits.is_empty(), "{waits:?}");
    assert_eq!(news(&ws, "state"), "working");

    agents(&mut ws, "codex", json!(["claude", "codex"]));
    assert_eq!(news(&ws, "state"), "paused");
    assert!(news(&ws, "why").contains("start with codex"));

    // Back with one that can, it goes on once the user says so.
    let sent = agents(&mut ws, "claude", json!(["claude", "codex"]));
    assert!(sent.is_empty(), "{sent:?}");
    let resume = json!({ "resume": { "agent": "claude", "mode": "plan", "name": "Claude" } });
    let again = one(&tell(&mut ws, resume), "past", "gather");
    let begun = says(&mut ws, "past", &again, chats_told());
    prompted(&mut ws, &begun, "c1");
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
    assert!((NOW - 20..=NOW).contains(&before), "{before}");
    // The last one done may share its moment with others: only it is skipped.
    let skip = list(&again, "skip");
    assert_eq!(skip, [format!("claude:{}", NOW + 1 - before)]);
}

#[test]
fn stopped_as_it_puts_things_together_it_shows_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    let gather = gathering(&mut ws);
    let begun = says(&mut ws, "past", &gather, chats_told());
    prompted(&mut ws, &begun, "c1");
    let begun = answers(&mut ws, "c1", PART);
    prompted(&mut ws, &begun, "c2");
    shell(&mut ws, "learn-stop");
    one(&shell(&mut ws, "learn"), "past", "find");
}

#[test]
fn chats_of_another_computer_come_only_when_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    let find = one(&shell(&mut ws, "learn"), "past", "find");
    let rows = json!([
        { "app": "claude", "name": "Claude", "session": "s", "repo": "/shop", "repo_name": "shop", "updated": 1 },
        { "app": "claude", "name": "Claude", "session": "t", "repo": "/client", "repo_name": "client", "updated": 1 },
    ]);
    says(
        &mut ws,
        "past",
        &find,
        json!({ "rows": rows, "done": true }),
    );

    let computers = format!("{YEAR}/learn-computers#computers");
    let hosts = |state: Value| {
        let mut host = json!({ "id": "box", "name": "Tower" });
        host.as_object_mut()
            .unwrap()
            .extend(state.as_object().unwrap().clone());
        json!([host])
    };
    let tell = |ws: &mut Workspace, from: &str, msg: Value| {
        ws.send(from, &computers, map(&msg));
        sent_by(ws, &computers)
    };
    let fresh = json!({ "reply": "initial-hosts", "ok": true, "hosts": hosts(json!({ "state": "copied", "at": 12 })) });
    ws.send("provider:past", &computers, map(&fresh));
    let quiet = ws.take_outbox();
    assert!(
        quiet
            .iter()
            .all(|(_, _, msg)| msg.get("import").is_none() && msg.get("find").is_none()),
        "{quiet:?}"
    );
    for stale in [
        json!({"copy":"gone"}),
        json!({"forget":"gone"}),
        json!({"sync":"gone","on":true}),
    ] {
        assert!(tell(&mut ws, &computers, stale).is_empty());
    }
    // Unticked, a project stays so as others come.
    self::tell(&mut ws, json!({ "project": 1 }));
    let import = one(
        &tell(&mut ws, &computers, json!({ "copy": "box" })),
        "past",
        "import",
    );
    assert_eq!(text(&import, "import"), "box");
    let twice = tell(&mut ws, &computers, json!({ "copy": "box" }));
    assert!(twice.is_empty(), "{twice:?}");
    let copied = hosts(json!({ "state": "copied", "chats": 2, "agents": ["OpenCode"] }));
    let copied = json!({ "reply": "copied", "ok": true, "hosts": copied });
    ws.send("provider:past", &computers, map(&copied));
    let find = one(&sent(&mut ws), "past", "find");
    let sync = one(
        &tell(&mut ws, &computers, json!({ "sync": "box", "on": true })),
        "past",
        "sync",
    );
    assert_eq!(text(&sync, "sync"), "box");
    assert_eq!(sync.get("on"), Some(&Data::Bool(true)));
    let synced = hosts(json!({ "state": "copied", "chats": 2, "sync": true }));
    tell(
        &mut ws,
        "provider:past",
        json!({ "reply": "sync", "ok": true, "hosts": synced }),
    );
    assert!(tell(&mut ws, &computers, json!({"sync":"box","on":true})).is_empty());
    let stop = one(
        &tell(&mut ws, &computers, json!({ "sync": "box", "on": false })),
        "past",
        "sync",
    );
    assert_eq!(stop.get("on"), Some(&Data::Bool(false)));
    let refresh = one(
        &tell(&mut ws, "provider:past", json!({ "refresh": true })),
        "past",
        "hosts",
    );
    assert_eq!(refresh.get("watch"), Some(&Data::Bool(true)));
    let latest = hosts(json!({ "state": "copied", "chats": 3, "at": 123 }));
    ws.send(
        "provider:past",
        &computers,
        map(&json!({ "reply": "hosts", "ok": true, "hosts": latest })),
    );
    let newer = one(&sent(&mut ws), "past", "find");
    assert_ne!(find.get("id"), newer.get("id"));
    let find = newer;
    let mut rows = rows.as_array().unwrap().clone();
    rows.push(json!({ "app": "opencode", "name": "OpenCode", "session": "u", "repo": "box:/srv/api", "repo_name": "api on Tower", "host": "Tower", "updated": 2 }));
    says(
        &mut ws,
        "past",
        &find,
        json!({ "rows": rows, "done": true }),
    );
    let gather = one(&self::tell(&mut ws, go()), "past", "gather");
    let picked = gather.get("gather").unwrap();
    assert_eq!(list(picked, "projects"), ["/shop", "box:/srv/api"]);
    assert_eq!(list(picked, "apps"), ["claude", "opencode"]);
}
