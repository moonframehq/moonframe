use {
    crate::{
        fetch::{Answer, Fetch},
        keep::{Keep, pass},
        provider::{
            Accounts, Asker, LONGEST, MAX_AT_ONCE, MAX_SHOWN, PATIENCE, heard, masked, party,
        },
        service::{ALL, Call, Method, Need, find},
    },
    moonframe_core::Data,
    moonframe_providers::{Event, Handle, Native, from_json, to_json},
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::{
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    },
};

// The socket's tests run where it is a file.
#[cfg(unix)]
use crate::mcp;

mod connected;
mod linear;

const TOKEN: &str = "fmu1-a-real-token";

#[derive(Clone, Default)]
struct Kept {
    record: Arc<Mutex<Option<String>>>,
    broken: Arc<Mutex<bool>>,
}

impl Kept {
    fn text(&self) -> String {
        self.record.lock().unwrap().clone().unwrap_or_default()
    }

    fn check(&self) -> Result<(), String> {
        if *self.broken.lock().unwrap() {
            return Err("the keychain is locked".to_owned());
        }
        Ok(())
    }
}

impl Keep for Kept {
    fn load(&self) -> Result<Option<SecretString>, String> {
        self.check()?;
        Ok(self.record.lock().unwrap().clone().map(SecretString::from))
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        self.check()?;
        *self.record.lock().unwrap() = Some(record.expose_secret().to_owned());
        Ok(())
    }
}

/// What the service answers, and what reached it.
#[derive(Clone)]
struct Net {
    status: Arc<Mutex<u16>>,
    calls: Arc<Mutex<Vec<(String, String)>>>,
}

struct Rig {
    accounts: Accounts,
    host: Handle,
    events: Arc<Mutex<Vec<Event>>>,
    net: Net,
    kept: Kept,
    /// What an agent of `window-1` is given.
    #[cfg(unix)]
    server: Value,
    sign_ins: usize,
    _dir: tempfile::TempDir,
}

/// Where the last provider started listens is the process's: held from its
/// start until the rig has read it.
static STARTS: Mutex<()> = Mutex::new(());

fn rig_with(kept: Kept) -> Rig {
    let _held = STARTS.lock();
    start(kept)
}

/// With [`STARTS`] held.
fn start(kept: Kept) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let events: Arc<Mutex<Vec<Event>>> = Arc::default();
    let sink = events.clone();
    let settings = from_json(&json!({ "accounts": ["shell"], "apps": ["linear#shown"] })).unwrap();
    let host = Handle::new(
        "accounts",
        dir.path(),
        settings,
        Arc::new(move |event| sink.lock().unwrap().push(event)),
    );
    let net = Net {
        status: Arc::new(Mutex::new(200)),
        calls: Arc::default(),
    };
    let on = net.clone();
    let fetch: Fetch = Arc::new(move |service, call, token| {
        let what = format!("{} {}", service.id, call.path);
        let mut calls = on.calls.lock().unwrap();
        calls.push((what, token.expose_secret().to_owned()));
        let status = if token.expose_secret().contains("wrong") {
            401
        } else {
            *on.status.lock().unwrap()
        };
        Ok(Answer {
            status,
            body: json!({
                "data": { "viewer": { "email": "alex@example.com" } },
                "username": if token.expose_secret().contains("sam") { "sam" } else { "alex@example.com" },
                "got": call.body,
            }),
        })
    });
    let mut accounts = Accounts::new(fetch, Some(Box::new(kept.clone())));
    accounts.start(&host).unwrap();
    #[cfg(unix)]
    let server = crate::servers("moonframe".as_ref(), "window-1").remove(0);
    Rig {
        accounts,
        host,
        events,
        net,
        kept,
        #[cfg(unix)]
        server,
        sign_ins: 0,
        _dir: dir,
    }
}

fn rig() -> Rig {
    rig_with(Kept::default())
}

fn signed_in() -> Rig {
    let mut rig = rig();
    rig.sign_in(TOKEN);
    rig
}

fn read(id: &str) -> Value {
    json!({ "id": id, "request": { "account": "fastmail", "path": "/jmap/session" } })
}

fn send(id: &str) -> Value {
    json!({ "id": id, "request": { "account": "fastmail", "path": "/jmap/api/", "body": {
        "using": [], "methodCalls": [["EmailSubmission/set", { "to": "sam@example.com" }, "a"]],
    } } })
}

impl Drop for Rig {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = std::fs::remove_file(self.server["args"][7].as_str().unwrap());
    }
}

impl Rig {
    fn say(&mut self, from: &str, message: Value) {
        let message = from_json(&message).unwrap();
        self.accounts.receive(&self.host, from, message);
        self.accounts.tick(&self.host);
    }

    /// Ticks until `from` was sent something `wanted` picks.
    fn told(&mut self, to: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            self.accounts.tick(&self.host);
            if let Some(found) = self.sent(to).into_iter().find(&wanted) {
                return found;
            }
            assert!(Instant::now() < until, "not told: {:?}", self.sent(to));
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn reply(&mut self, to: &str, id: &str) -> Value {
        self.told(to, |message| message["reply"] == id)
    }

    fn sent(&self, mod_name: &str) -> Vec<Value> {
        let events = self.events.lock().unwrap();
        events
            .iter()
            .filter_map(|event| match event {
                Event::Sent { to, msg, .. } if to == mod_name => Some(to_json(msg)),
                _ => None,
            })
            .collect()
    }

    fn published(&self) -> Value {
        let events = self.events.lock().unwrap();
        let last = events.iter().rev().find_map(|event| match event {
            Event::Published { data, .. } => Some(to_json(data)),
            _ => None,
        });
        last.unwrap()
    }

    fn status(&self) -> Value {
        let published = self.published();
        let services = published["services"].as_array().unwrap();
        let fastmail = services.iter().find(|one| one["id"] == "fastmail");
        fastmail.unwrap()["auth"]["status"].clone()
    }

    /// The open questions, as `(id, party, kind)`.
    fn asks(&self) -> Vec<(u64, String, String)> {
        let published = self.published();
        let asks = published["asks"].as_array().cloned().unwrap_or_default();
        asks.iter()
            .map(|ask| {
                let text = |key: &str| ask[key].as_str().unwrap().to_owned();
                (ask["id"].as_u64().unwrap(), text("party"), text("kind"))
            })
            .collect()
    }

    fn sign_in(&mut self, token: &str) {
        self.sign_ins += 1;
        let id = format!("in-{}", self.sign_ins);
        self.say(
            "shell",
            json!({ "id": id, "account": "fastmail", "token": token }),
        );
        self.reply("shell", &id);
    }

    fn answer(&mut self, allow: bool) {
        let id = self.asks()[0].0;
        self.say("shell", json!({ "answer": id, "allow": allow }));
    }

    fn calls(&self) -> usize {
        self.net.calls.lock().unwrap().len()
    }
}

#[test]
fn a_token_is_tried_then_kept_and_never_shown() {
    let mut rig = rig();
    rig.sign_in("fmu1-wrong-token");
    assert_eq!(rig.status(), "signed_out");
    assert!(!rig.kept.text().contains("wrong"));
    rig.sign_in(TOKEN);
    assert_eq!(rig.status(), "signed_in");
    assert!(rig.kept.text().contains(TOKEN));
    for event in rig.events.lock().unwrap().iter() {
        let text = match event {
            Event::Published { data, .. } => to_json(data).to_string(),
            Event::Sent { msg, .. } => to_json(msg).to_string(),
            _ => String::new(),
        };
        assert!(!text.contains(TOKEN), "{text}");
    }
    let published = rig.published().to_string();
    assert!(published.contains("al…@example.com") && !published.contains("alex"));
    assert_eq!(masked("sk"), "sk…");
}

#[test]
fn only_the_named_mods_sign_in_or_answer() {
    let mut rig = rig();
    rig.say("window-1", json!({ "account": "fastmail", "token": TOKEN }));
    assert_eq!(rig.calls(), 0);
    rig.sign_in(TOKEN);
    rig.say("window-1", read("a"));
    let id = rig.asks()[0].0;
    rig.say("window-1", json!({ "answer": id, "allow": true }));
    rig.say(
        "window-1",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    rig.say(
        "window-1",
        json!({ "sign_out": true, "account": "fastmail" }),
    );
    assert_eq!(rig.asks().len(), 1);
    assert_eq!(rig.status(), "signed_in");
    assert_eq!(rig.published()["grants"], json!([]));
}

#[test]
fn reading_is_allowed_once_for_each_chat() {
    let mut rig = signed_in();
    rig.say("window-1#shown", read("a"));
    rig.say("window-1", read("b"));
    assert_eq!(rig.asks().len(), 1, "one question for both");
    rig.answer(true);
    assert_eq!(rig.reply("window-1#shown", "a")["ok"], true);
    assert_eq!(
        rig.reply("window-1", "b")["body"]["username"],
        "alex@example.com"
    );
    rig.say("window-1", read("c"));
    assert_eq!(rig.reply("window-1", "c")["status"], 200);
    assert!(rig.asks().is_empty());
    rig.say("window-2", read("d"));
    assert_eq!(rig.asks()[0].1, "window-2", "another chat asks for itself");
}

#[test]
fn a_change_asks_every_time_and_shows_what_it_sends() {
    let mut rig = signed_in();
    rig.say(
        "shell",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    let before = rig.calls();
    for id in ["a", "b"] {
        rig.say("window-1", send(id));
        let (ask, _, kind) = rig.asks()[0].clone();
        assert_eq!(kind, "change");
        assert_eq!(rig.asks().len(), 1);
        let told = rig.told("shell", |message| message["ask"] == ask);
        assert_eq!(told["what"], "send mail");
        assert!(told["text"].as_str().unwrap().contains("sam@example.com"));
        rig.answer(id == "a");
        let reply = rig.reply("window-1", id);
        assert_eq!(reply["ok"], id == "a", "{reply}");
    }
    assert_eq!(rig.calls(), before + 1, "the one refused was not made");
    assert!(!rig.published().to_string().contains("sam@example.com"));
}

#[test]
fn what_hides_in_a_change_is_written_out() {
    let mut rig = signed_in();
    rig.say(
        "shell",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    let mut sly = send("a");
    sly["request"]["body"]["note"] = json!("to \u{202e}mas\u{200b}");
    rig.say("window-1", sly);
    let told = rig.told("shell", |message| message["text"].is_string());
    let text = told["text"].as_str().unwrap();
    assert!(text.contains("\\u{202e}mas\\u{200b}"), "{text}");
}

#[test]
fn a_first_change_takes_both_answers() {
    let mut rig = signed_in();
    let before = rig.calls();
    rig.say("window-1", send("a"));
    assert_eq!(rig.asks()[0].2, "access");
    let id = rig.asks()[0].0;
    assert_eq!(
        rig.told("shell", |message| message["ask"] == id),
        json!({ "ask": id })
    );
    rig.answer(true);
    assert_eq!(rig.asks()[0].2, "change");
    assert_eq!(rig.calls(), before);
    rig.answer(true);
    assert_eq!(rig.reply("window-1", "a")["ok"], true);
}

#[test]
fn a_no_is_not_asked_again_until_the_user_allows_it() {
    let mut rig = signed_in();
    rig.say("window-1", read("a"));
    rig.answer(false);
    assert_eq!(rig.reply("window-1", "a")["ok"], false);
    rig.say("window-1", read("b"));
    assert_eq!(rig.reply("window-1", "b")["ok"], false);
    assert!(rig.asks().is_empty());
    rig.say(
        "shell",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    rig.say("window-1", read("c"));
    assert_eq!(rig.reply("window-1", "c")["ok"], true);
}

#[test]
fn a_request_waits_for_the_sign_in() {
    let mut rig = rig();
    rig.say("window-1", read("a"));
    let ask = rig.asks()[0].0;
    rig.say("shell", json!({ "answer": ask, "allow": true }));
    assert_eq!(rig.asks().len(), 1, "nothing to allow before the sign-in");
    rig.sign_in(TOKEN);
    rig.answer(true);
    assert_eq!(rig.reply("window-1", "a")["ok"], true);
}

#[test]
fn what_waited_too_long_is_never_made() {
    let mut rig = signed_in();
    let before = rig.calls();
    rig.say("window-1", read("a"));
    let ask = rig.asks()[0].0;
    assert!(rig.accounts.needs_tick());
    rig.accounts.expire(
        &rig.host,
        Instant::now() + PATIENCE + Duration::from_secs(1),
    );
    assert_eq!(rig.reply("window-1", "a")["ok"], false);
    assert!(!rig.accounts.needs_tick(), "idle once nothing waits");
    rig.say("shell", json!({ "answer": ask, "allow": true }));
    assert_eq!(rig.published()["grants"], json!([]));
    assert_eq!(rig.calls(), before);
}

#[test]
fn revoking_and_signing_out_take_the_account_back() {
    let mut rig = signed_in();
    for window in ["window-1", "window-2"] {
        rig.say("shell", json!({ "allow": window, "account": "fastmail" }));
    }
    rig.say("shell", json!({ "revoke": "window-1" }));
    rig.say("window-1", read("a"));
    assert_eq!(rig.asks().len(), 1);
    rig.say(
        "shell",
        json!({ "id": "out", "account": "fastmail", "sign_out": true }),
    );
    assert_eq!(rig.reply("shell", "out")["ok"], true);
    assert_eq!(rig.reply("window-1", "a")["ok"], false);
    assert_eq!(rig.status(), "signed_out");
    assert_eq!(rig.published()["grants"], json!([]));
    assert!(!rig.kept.text().contains(TOKEN));
}

#[test]
fn a_token_the_service_drops_is_forgotten() {
    let mut rig = signed_in();
    rig.say(
        "shell",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    *rig.net.status.lock().unwrap() = 401;
    rig.say("window-1", read("a"));
    assert_eq!(rig.reply("window-1", "a")["ok"], false);
    assert_eq!(rig.status(), "expired");
    assert!(!rig.kept.text().contains(TOKEN));
}

#[test]
fn who_might_use_one_persons_account_may_not_use_anothers() {
    for (token, kept) in [(TOKEN, 1), ("fmu1-token-of-sam", 0)] {
        let mut rig = signed_in();
        rig.say(
            "shell",
            json!({ "allow": "window-1", "account": "fastmail" }),
        );
        // It runs out, and the app opens again, before the next sign-in.
        *rig.net.status.lock().unwrap() = 401;
        rig.say("window-1", read("a"));
        rig.reply("window-1", "a");
        let mut next = rig_with(rig.kept.clone());
        next.sign_in(token);
        assert_eq!(next.status(), "signed_in");
        let grants = next.published()["grants"].as_array().unwrap().len();
        assert_eq!(grants, kept, "{token}");
    }
}

#[test]
fn sign_ins_and_grants_outlive_a_launch() {
    let mut first = signed_in();
    first.say(
        "shell",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    let mut next = rig_with(first.kept.clone());
    assert_eq!(next.status(), "signed_in");
    next.say("window-1", read("a"));
    assert_eq!(next.reply("window-1", "a")["ok"], true);
}

#[test]
fn a_record_that_cant_be_read_is_not_written_over() {
    let kept = signed_in().kept.clone();
    let before = kept.text();
    *kept.broken.lock().unwrap() = true;
    let mut rig = rig_with(kept.clone());
    assert!(rig.published().to_string().contains("keychain is locked"));
    rig.sign_in("fmu1-another-token");
    assert_eq!(kept.text(), before);
    // Unlocked: the sign-in it had is read before another is taken.
    *kept.broken.lock().unwrap() = false;
    rig.sign_in("fmu1-wrong-token");
    assert!(kept.text().contains(TOKEN));
    assert_eq!(rig.status(), "signed_in");
}

#[test]
fn too_much_at_once_or_to_show_is_refused() {
    let mut rig = signed_in();
    let mut long = send("long");
    long["request"]["body"]["more"] = json!("x".repeat(MAX_SHOWN));
    rig.say("window-1", long);
    assert_eq!(rig.reply("window-1", "long")["ok"], false);
    for _ in 0..MAX_AT_ONCE {
        rig.say("window-1", read("a"));
    }
    assert!(rig.sent("window-1").len() == 1);
    rig.say("window-1", read("over"));
    assert_eq!(rig.reply("window-1", "over")["ok"], false);
}

/// No thread can start: what asked is told, and nothing stays stuck.
#[test]
fn work_that_cannot_start_fails_and_lets_go() {
    let mut rig = signed_in();
    rig.say(
        "shell",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    let threads = std::mem::replace(&mut rig.accounts.spawns, |_| {
        Err(std::io::ErrorKind::WouldBlock.into())
    });
    for at in 0..=MAX_AT_ONCE {
        let id = format!("r{at}");
        rig.say("window-1", read(&id));
        let error = rig.reply("window-1", &id)["error"].to_string();
        assert!(error.contains("could not start"), "{error}");
    }
    rig.sign_in("fmu1-another-token");
    assert_eq!(rig.status(), "signed_in");
    assert!(rig.kept.text().contains(TOKEN));
    rig.accounts.spawns = threads;
    rig.say("window-1", read("after"));
    assert_eq!(rig.reply("window-1", "after")["ok"], true);
    rig.sign_in("fmu1-another-token");
    assert!(rig.kept.text().contains("another"));
}

/// Its tool was told that it failed: the change is not made as well.
#[test]
fn a_change_whose_agent_stopped_waiting_is_not_made() {
    let mut rig = signed_in();
    rig.say(
        "shell",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    let before = rig.calls();
    let mut ask = |waits: &Arc<()>| {
        let (asker, answers) = std::sync::mpsc::channel();
        let asker = Asker::Agent(asker, Arc::downgrade(waits));
        let args = &send("")["request"];
        rig.accounts
            .agent(&rig.host, "window-1", "account_request", args, asker);
        rig.accounts.tick(&rig.host);
        answers
    };
    let gone = Arc::new(());
    let _answers = ask(&gone);
    drop(gone);
    let waits = Arc::new(());
    let answers = ask(&waits);
    assert_eq!(rig.asks().len(), 1, "the first question closed");
    // It stops between the question and the answer.
    drop(waits);
    let id = rig.asks()[0].0;
    let yes = from_json(&json!({ "answer": id, "allow": true })).unwrap();
    rig.accounts.receive(&rig.host, "shell", yes);
    rig.accounts.tick(&rig.host);
    assert!(answers.try_recv().is_err());
    assert_eq!(rig.calls(), before);
}

#[test]
fn two_questions_wait_no_longer_than_the_agent_does() {
    let mut rig = signed_in();
    rig.say("window-1", send("a"));
    rig.answer(true);
    assert_eq!(rig.asks()[0].2, "change");
    let now = Instant::now();
    rig.accounts
        .expire(&rig.host, now + PATIENCE - Duration::from_secs(5));
    assert_eq!(rig.asks().len(), 1, "a question of its own time");
    rig.accounts.expire(&rig.host, now + LONGEST);
    assert_eq!(rig.reply("window-1", "a")["ok"], false);
}

/// The keychain was locked as the app opened: a chat of the run before, and
/// one started meanwhile, both keep their tools once it opens.
#[cfg(unix)]
#[test]
fn chats_keep_their_tools_once_the_keychain_opens() {
    let _held = STARTS.lock();
    let first = {
        let mut first = start(Kept::default());
        first.sign_in(TOKEN);
        first
    };
    let kept = first.kept.clone();
    let read_pass =
        |server: &Value| std::fs::read_to_string(server["args"][7].as_str().unwrap()).unwrap();
    let old = read_pass(&first.server);
    drop(first);
    *kept.broken.lock().unwrap() = true;
    let mut rig = start(kept.clone());
    let meanwhile = read_pass(&rig.server);
    assert_ne!(old, meanwhile);
    let socket = rig.server["args"][3].as_str().unwrap().to_owned();
    *kept.broken.lock().unwrap() = false;
    rig.say("shell", json!({ "save": true }));
    for pass in [old.clone(), meanwhile] {
        let socket = socket.clone();
        let asked = std::thread::spawn(move || {
            mcp::ask(socket.as_ref(), "window-1", &pass, "accounts", &json!({}))
        });
        let until = Instant::now() + Duration::from_secs(20);
        while !asked.is_finished() {
            rig.accounts.tick(&rig.host);
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(asked.join().unwrap().unwrap().contains("fastmail"));
    }
    let next = crate::servers("moonframe".as_ref(), "window-1").remove(0);
    assert_eq!(read_pass(&next), old, "a new chat's outlives the launch");
}

#[test]
fn requests_go_only_to_a_services_own_paths() {
    let need = |id: &str, post: bool, path: &str, body: Value| {
        let call = Call {
            method: if post {
                Method::Post
            } else {
                Method::Get
            },
            path: path.to_owned(),
            body: Some(body),
        };
        find(id).unwrap().need(&call)
    };
    for path in [
        "",
        "/",
        "@evil.example/",
        "/jmap/api",
        "/jmap/session?x",
        "/jmap/../x",
    ] {
        assert!(
            need("fastmail", false, path, Value::Null).is_err(),
            "{path}"
        );
    }
    assert!(need("anthropic", true, "/v1/files", json!({})).is_err());
    assert!(need("anthropic", true, "/v1/messages", json!({ "stream": true })).is_err());
    assert_eq!(
        need("anthropic", true, "/v1/messages", json!({})),
        Ok(Need::Read)
    );
    for service in ALL {
        assert!(service.origin.starts_with("https://"));
        let body = service.check_body;
        let check = Call {
            method: if body.is_some() {
                Method::Post
            } else {
                Method::Get
            },
            path: service.check.to_owned(),
            body: body.map(|body| serde_json::from_str(body).unwrap()),
        };
        assert_eq!(service.need(&check), Ok(Need::Read), "{}", service.id);
    }
}

#[test]
fn jmap_reads_are_told_from_changes() {
    let need = |names: &[&str]| {
        let calls: Vec<Value> = names.iter().map(|name| json!([name, {}, "a"])).collect();
        find("fastmail").unwrap().need(&Call {
            method: Method::Post,
            path: "/jmap/api/".to_owned(),
            body: Some(json!({ "methodCalls": calls })),
        })
    };
    assert_eq!(
        need(&["Email/query", "Email/get", "Core/echo"]),
        Ok(Need::Read)
    );
    for name in [
        "Email/set",
        "Email/import",
        "Email/copy",
        "Odd/new",
        "Email",
        "x/get/set",
    ] {
        let need = need(&["Email/get", name]);
        assert!(matches!(need, Ok(Need::Change(_))), "{name}: {need:?}");
    }
    assert!(need(&[]).is_err());
}

#[test]
fn github_reads_by_queries_and_names_what_it_changes() {
    let need = |method: Method, path: &str, body: Value| {
        find("github").unwrap().need(&Call {
            method,
            path: path.to_owned(),
            body: Some(body),
        })
    };
    let query = |text: &str| need(Method::Post, "/graphql", json!({ "query": text }));
    assert_eq!(query("query { viewer { login } }"), Ok(Need::Read));
    for text in [
        "mutation { x }",
        "query A { viewer { login } } mutation B { x }",
        "subscription { x }",
    ] {
        assert!(query(text).is_err(), "{text}");
    }
    assert!(need(Method::Post, "/graphql", json!({ "id": "stored" })).is_err());
    let change = |what: &str| Ok(Need::Change(what.to_owned()));
    let pull = "/repos/harbor/desk.app/pulls/482";
    let sha = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(
        need(Method::Put, &format!("{pull}/merge"), json!({ "sha": sha })),
        change("merge pull request #482 of harbor/desk.app at commit 0123456")
    );
    // A yes is for the commit that was read, so both have to name it whole.
    let not_hex = "z".repeat(40);
    for commit in [json!(null), json!("0123456"), json!(not_hex), json!(7)] {
        for (method, action, body) in [
            (Method::Put, "merge", json!({ "sha": commit })),
            (
                Method::Post,
                "reviews",
                json!({ "event": "APPROVE", "commit_id": commit }),
            ),
        ] {
            let path = format!("{pull}/{action}");
            assert!(need(method, &path, body).is_err(), "{action} {commit}");
        }
    }
    assert_eq!(
        need(
            Method::Post,
            &format!("{pull}/reviews"),
            json!({ "event": "APPROVE", "commit_id": sha })
        ),
        change("approve pull request #482 of harbor/desk.app at commit 0123456")
    );
    assert_eq!(
        need(
            Method::Post,
            "/repos/harbor/desk/issues/7/comments",
            json!({ "body": "Thanks" })
        ),
        change("comment on #7 of harbor/desk")
    );
    for path in [
        "/repos/harbor/desk/pulls/482/merge?x",
        "/repos/harbor/desk/pulls/x/merge",
        "/repos/harbor/../pulls/482/merge",
        "/repos/harbor/a%2fb/pulls/482/merge",
        "/repos/harbor//pulls/482/merge",
        "/repos/harbor/desk/pulls/482/merge/more",
        "/repos/*/*/pulls/*/merge",
    ] {
        assert!(
            need(Method::Put, path, json!({ "sha": sha })).is_err(),
            "{path}"
        );
    }
    assert!(need(Method::Post, &format!("{pull}/merge"), json!({})).is_err());
}

#[test]
fn a_window_is_one_party_only_where_the_shell_mounts_it() {
    for from in [
        "window-7",
        "window-7#shown",
        "window-7#shown/table#1",
        "window-7/x",
    ] {
        assert_eq!(party(from), Some("window-7"));
    }
    // As the app keeps one that another mod mounts.
    assert_eq!(party("evil/window-7#shown"), Some("evil"));
    // Any mod may mount this one, with props of its choosing.
    assert_eq!(party("mail#main"), None);
    let mut rig = signed_in();
    rig.say(
        "shell",
        json!({ "allow": "window-7", "account": "fastmail" }),
    );
    let before = rig.calls();
    rig.say("evil/window-7#shown", read("a"));
    assert_eq!(rig.asks()[0].1, "evil", "it asks for itself");
    rig.say("mail#main", read("b"));
    assert_eq!(rig.reply("mail#main", "b")["ok"], false);
    assert_eq!(rig.calls(), before);
}

/// The answer is there, but not heard, as the user takes the account back.
#[test]
fn an_answer_under_way_is_not_told_once_taken_back() {
    let mut rig = signed_in();
    for window in ["window-1", "window-2"] {
        rig.say("shell", json!({ "allow": window, "account": "fastmail" }));
    }
    let mut hear = |from: &str, message: Value| {
        let message = from_json(&message).unwrap();
        rig.accounts.receive(&rig.host, from, message);
    };
    hear("window-1", read("a"));
    hear("window-2", read("b"));
    hear("shell", json!({ "revoke": "window-1" }));
    // Allowed again before it came: what it asked before stays untold.
    hear(
        "shell",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    hear("window-1", read("c"));
    let late = rig.reply("window-1", "a");
    assert_eq!(late["ok"], false);
    assert!(!late.to_string().contains("alex"), "{late}");
    assert_eq!(rig.reply("window-1", "c")["ok"], true);
    assert_eq!(rig.reply("window-2", "b")["ok"], true);
}

#[test]
fn what_could_not_be_saved_is_shown_until_it_is() {
    let mut rig = signed_in();
    rig.say(
        "shell",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    let kept = rig.kept.clone();
    *kept.broken.lock().unwrap() = true;
    rig.say("shell", json!({ "revoke": "window-1" }));
    assert_eq!(rig.published()["grants"], json!([]));
    assert_eq!(rig.published()["unsaved"], "the keychain is locked");
    assert!(kept.text().contains("window-1"));
    rig.say("window-1", json!({ "save": true }));
    rig.say("shell", json!({ "save": true }));
    assert!(rig.published()["unsaved"].is_string());
    *kept.broken.lock().unwrap() = false;
    rig.say("shell", json!({ "save": true }));
    assert_eq!(rig.published()["unsaved"], Value::Null);
    assert!(!kept.text().contains("window-1"));
}

/// A chat is deleted while the saved grants can't be read.
#[test]
fn what_is_taken_back_unread_goes_once_it_is_read() {
    let mut first = signed_in();
    for window in ["window-1", "window-2"] {
        first.say("shell", json!({ "allow": window, "account": "fastmail" }));
    }
    let kept = first.kept.clone();
    *kept.broken.lock().unwrap() = true;
    let mut rig = rig_with(kept.clone());
    rig.say("shell", json!({ "revoke": "window-1" }));
    assert!(rig.published()["unsaved"].is_string());
    *kept.broken.lock().unwrap() = false;
    rig.say("shell", json!({ "save": true }));
    assert_eq!(rig.published()["unsaved"], Value::Null);
    assert!(!kept.text().contains("window-1") && kept.text().contains("window-2"));
    assert_eq!(rig.status(), "signed_in");
}

#[test]
fn a_change_waiting_is_not_made_in_another_persons_account() {
    let mut rig = signed_in();
    rig.say(
        "shell",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    rig.say("window-1", send("a"));
    assert_eq!(rig.asks()[0].2, "change");
    rig.sign_in("fmu1-token-of-sam");
    assert_eq!(rig.reply("window-1", "a")["ok"], false);
    assert!(rig.asks().is_empty());
}

#[test]
fn a_pass_speaks_for_its_own_window_only() {
    let line = |window: &str, pass: &str| {
        json!({ "window": window, "pass": pass, "tool": "accounts", "args": {} }).to_string()
    };
    let secrets = ["older".to_owned(), "secret".to_owned()];
    let own = pass("secret", "window-1");
    assert!(heard(&line("window-1", &pass("older", "window-1")), &secrets).is_ok());
    assert_eq!(
        heard(&line("window-1", &own), &secrets).unwrap().0,
        "window-1"
    );
    assert!(heard(&line("window-2", &own), &secrets).is_err());
    assert!(heard(&line("window-1", ""), &secrets).is_err());
    assert!(heard(&line("", &pass("secret", "")), &secrets).is_err());
    assert!(heard("{", &secrets).is_err());
}

/// An agent's tool over the real socket: it asks, the user says yes in the
/// app, and the answer comes back.
#[cfg(unix)]
#[test]
fn an_agent_asks_over_the_socket() {
    let mut rig = signed_in();
    let args: Vec<String> = rig.server["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap().to_owned())
        .collect();
    let pass = std::fs::read_to_string(&args[7]).unwrap();
    let listed = rig.server.to_string();
    assert!(
        !pass.is_empty() && !listed.contains(&pass),
        "no pass in `ps`"
    );
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &std::fs::metadata(&args[7]).unwrap().permissions(),
    );
    assert_eq!(mode & 0o777, 0o600);
    let ask = |tool: &'static str, args_of: Value| {
        let (socket, pass) = (args[3].clone(), pass.clone());
        std::thread::spawn(move || mcp::ask(socket.as_ref(), "window-1", &pass, tool, &args_of))
    };
    let listed = ask("accounts", json!({}));
    let asked = ask("account_request", read("")["request"].clone());
    let until = Instant::now() + Duration::from_secs(20);
    while rig.asks().is_empty() || !listed.is_finished() {
        rig.accounts.tick(&rig.host);
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(rig.asks()[0].1, "window-1");
    rig.answer(true);
    while !asked.is_finished() {
        rig.accounts.tick(&rig.host);
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    let listed = listed.join().unwrap().unwrap();
    assert!(listed.contains("\"signed_in\":true") && !listed.contains(TOKEN));
    assert!(asked.join().unwrap().unwrap().contains("alex@example.com"));
}

#[test]
fn a_reply_past_the_bounds_says_to_ask_for_less() {
    let mut rig = signed_in();
    rig.say(
        "shell",
        json!({ "allow": "window-1", "account": "fastmail" }),
    );
    let many: Vec<u32> = (0..20_000).collect();
    let message = Data::map([
        ("id", "a".into()),
        (
            "request",
            Data::map([
                ("account", "fastmail".into()),
                ("path", "/jmap/api/".into()),
                (
                    "body",
                    json!({ "methodCalls": [["Email/get", {}, "a"]], "many": many })
                        .to_string()
                        .into(),
                ),
            ]),
        ),
    ]);
    rig.accounts.receive(&rig.host, "window-1", message);
    let reply = rig.reply("window-1", "a");
    assert_eq!(reply["ok"], false);
    assert!(reply["error"].as_str().unwrap().contains("ask for less"));
}

/// The app starts a chat as it opens, when the provider may not listen yet.
#[cfg(unix)]
#[test]
fn a_chat_started_early_waits_for_the_provider() {
    let _held = STARTS.lock();
    let _provider = crate::native();
    let chat = std::thread::spawn(|| crate::servers("moonframe".as_ref(), "window-9"));
    std::thread::sleep(Duration::from_millis(50));
    let rig = start(Kept::default());
    let server = chat.join().unwrap().remove(0);
    assert_eq!(server["args"][5], "window-9");
    let _ = std::fs::remove_file(server["args"][7].as_str().unwrap());
    drop(rig);
}
