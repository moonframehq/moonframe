use {
    super::*,
    crate::Serving,
    moonframe_connections::State,
    secrecy::ExposeSecret as _,
    std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    },
};

const TOKEN: &str = "123456789:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const PAGE: &str = "settings-connections/connection-catalogue#page";
const ALEX: i64 = 5_550_142_317;

#[derive(Clone, Default)]
struct Kept {
    record: Arc<Mutex<Option<String>>>,
    locked: Arc<Mutex<bool>>,
}

impl Keep for Kept {
    fn load(&self) -> Result<Option<SecretString>, String> {
        Ok(self.record.lock().unwrap().clone().map(SecretString::from))
    }

    fn save(&self, record: Option<&SecretString>) -> Result<(), String> {
        if *self.locked.lock().unwrap() {
            return Err("the keychain is locked".to_owned());
        }
        *self.record.lock().unwrap() = record.map(|record| record.expose_secret().to_owned());
        Ok(())
    }
}

/// Telegram, as far as the bot sees it.
#[derive(Clone, Default)]
struct Net {
    /// What the bot said, to whom.
    said: Arc<Mutex<Vec<(i64, String)>>>,
    hook: Arc<Mutex<String>>,
}

struct Rig {
    telegram: Telegram,
    host: Handle,
    seen: Arc<Mutex<Vec<moonframe_providers::Event>>>,
    net: Net,
    kept: Kept,
    hub: Hub,
    _serving: Serving,
    _dir: tempfile::TempDir,
}

fn rig(kept: Kept) -> Rig {
    let net = Net::default();
    let there = net.clone();
    let call: Call = Arc::new(move |token, method, args| {
        assert_eq!(token.expose_secret(), TOKEN);
        match method {
            "getMe" => Ok(json!({ "id": 1, "is_bot": true, "username": "alex_simple_bot" })),
            "getWebhookInfo" => Ok(json!({ "url": *there.hook.lock().unwrap() })),
            "sendMessage" => {
                let to = args["chat_id"].as_i64().unwrap();
                let text = args["text"].as_str().unwrap().to_owned();
                there.said.lock().unwrap().push((to, text));
                Ok(Value::Null)
            },
            "getUpdates" => {
                // The tests hand messages over themselves.
                thread::sleep(Duration::from_millis(20));
                Ok(json!([]))
            },
            _ => Ok(Value::Null),
        }
    });
    let hub = Hub::default();
    let serving = hub.serve(|| {});
    let dir = tempfile::tempdir().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events: moonframe_providers::Events = {
        let seen = Arc::clone(&seen);
        Arc::new(move |event| seen.lock().unwrap().push(event))
    };
    let settings = json!({ "keepers": ["settings-connections"], "title": "Simple" });
    let settings = from_json(&settings).unwrap();
    let host = Handle::new("telegram", dir.path(), settings, events);
    let mut telegram = Telegram::new(call, hub.clone(), Some(Box::new(kept.clone())));
    telegram.start(&host).unwrap();
    Rig {
        telegram,
        host,
        seen,
        net,
        kept,
        hub,
        _serving: serving,
        _dir: dir,
    }
}

impl Rig {
    fn send_from(&mut self, from: &str, message: &Value) {
        let message = from_json(message).unwrap();
        self.telegram.receive(&self.host, from, message);
    }

    fn send(&mut self, message: &Value) {
        self.send_from(PAGE, message);
    }

    fn step(&self) -> Value {
        self.telegram.stands()["step"].clone()
    }

    /// Runs the provider until `done`, or fails.
    fn until(&mut self, done: impl Fn(&Self) -> bool) {
        for _ in 0..500 {
            self.telegram.tick(&self.host);
            if done(self) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("it did not come to that");
    }

    fn hears(&mut self, message: Value) {
        self.telegram.heard(listen::News::Messages(vec![message]));
        self.telegram.after(&self.host);
    }

    fn prompt(&self, chat: Option<&str>, text: &str) -> (String, Ask) {
        let chat = chat.map(str::to_owned);
        let thread = self.telegram.thread;
        (self.telegram.channel(), Ask::Prompt {
            place: Place { thread, chat },
            text: text.to_owned(),
        })
    }

    fn code(&self) -> String {
        self.telegram.pairing.as_ref().unwrap().code.clone()
    }

    fn said(&mut self, count: usize) -> Vec<(i64, String)> {
        self.until(|rig| rig.net.said.lock().unwrap().len() >= count);
        std::mem::take(&mut self.net.said.lock().unwrap())
    }

    /// Paired with Alex, and what was said for that is over.
    fn paired(&mut self) {
        self.send(&json!({ "connect": TOKEN }));
        self.until(|rig| rig.step() == "pair");
        let start = format!("/start {}", self.code());
        self.hears(wrote(ALEX, &start));
        self.send(&json!({ "confirm": ALEX.to_string() }));
        assert_eq!(self.step(), "done");
        self.said(2);
    }
}

fn wrote(id: i64, text: &str) -> Value {
    json!({
        "from": { "id": id, "is_bot": false, "first_name": "Alex", "username": "alexmartin" },
        "chat": { "id": id, "type": "private" }, "date": now(), "text": text,
    })
}

#[test]
fn a_bot_is_paired_by_its_link_and_the_users_yes() {
    let mut rig = rig(Kept::default());
    rig.send(&json!({ "look": true }));
    assert_eq!(rig.step(), "bot");
    rig.send(&json!({ "connect": "hello" }));
    assert!(rig.telegram.stands()["error"].is_string());
    rig.send(&json!({ "connect": TOKEN }));
    rig.until(|rig| rig.step() == "pair");
    let code = rig.code();
    let link = format!("https://t.me/alex_simple_bot?start={code}");
    assert_eq!(rig.telegram.stands()["link"], link);

    // Only a Start with the code means anything, and it does once.
    rig.hears(wrote(1, "/start"));
    rig.hears(wrote(1, "/start 0000"));
    rig.hears(wrote(1, "Let me in"));
    assert_eq!(rig.step(), "pair");
    rig.hears(wrote(ALEX, &format!("/start {code}")));
    assert_eq!(rig.step(), "confirm");
    rig.hears(wrote(1, &format!("/start {code}")));
    assert_eq!(rig.telegram.stands()["person"]["id"], ALEX.to_string());
    // Nothing they write counts before the yes, which is for who was shown.
    rig.hears(wrote(ALEX, "Hello"));
    rig.send(&json!({ "confirm": "1" }));
    assert_eq!(rig.step(), "confirm");
    assert!(rig.hub.take().is_empty());
    rig.send(&json!({ "confirm": ALEX.to_string() }));
    assert_eq!(rig.step(), "done");
    let said = rig.said(2);
    assert!(said.iter().all(|(to, _)| *to == ALEX), "{said:?}");
}

#[test]
fn a_refused_or_late_link_pairs_nobody() {
    let mut rig = rig(Kept::default());
    rig.send(&json!({ "connect": TOKEN }));
    rig.until(|rig| rig.step() == "pair");
    let first = rig.code();
    rig.hears(wrote(1, &format!("/start {first}")));
    rig.send(&json!({ "refuse": true }));
    assert_eq!(rig.step(), "pair");
    assert_ne!(rig.code(), first);
    rig.hears(wrote(1, &format!("/start {first}")));
    assert_eq!(rig.step(), "pair");

    let code = rig.code();
    rig.telegram.pairing.as_mut().unwrap().until = Instant::now();
    rig.telegram.after(&rig.host);
    assert_eq!(rig.telegram.stands()["expired"], true);
    assert!(rig.telegram.listening.is_none());
    rig.hears(wrote(1, &format!("/start {code}")));
    assert_eq!(rig.step(), "pair");
}

#[test]
fn only_the_one_paired_reaches_the_chats_and_only_alone() {
    let mut rig = rig(Kept::default());
    rig.paired();
    // The same name, another number.
    rig.hears(wrote(1, "Read me the mail"));
    let mut group = wrote(ALEX, "In a group");
    group["chat"] = json!({ "id": -100, "type": "group" });
    rig.hears(group);
    let mut bot = wrote(ALEX, "A bot");
    bot["from"]["is_bot"] = json!(true);
    rig.hears(bot);
    assert!(rig.hub.take().is_empty());

    rig.hears(wrote(ALEX, " What is next? "));
    assert_eq!(rig.hub.take(), [rig.prompt(None, "What is next?")]);
    let thread = rig.telegram.thread;
    let started = |chat: &str| Told::Started {
        thread,
        chat: chat.to_owned(),
    };
    rig.telegram.told(started("c1"));
    rig.hears(wrote(ALEX, "And then?"));
    assert_eq!(rig.hub.take(), [rig.prompt(Some("c1"), "And then?")]);
    assert!(rig.net.said.lock().unwrap().is_empty());
    rig.hears(wrote(ALEX, "/new@alex_simple_bot"));
    rig.hears(wrote(ALEX, "Another"));
    assert_eq!(rig.hub.take(), [rig.prompt(None, "Another")]);
    assert_ne!(rig.telegram.thread, thread);
    // The chat of before `/new`, told of late, is not gone back to.
    rig.telegram.told(started("c1"));
    rig.hears(wrote(ALEX, "Still another"));
    assert_eq!(rig.hub.take(), [rig.prompt(None, "Still another")]);
}

#[test]
fn what_was_written_while_the_app_was_closed_is_not_done() {
    let mut rig = rig(Kept::default());
    rig.paired();
    let mut old = wrote(ALEX, "Delete the old branch");
    old["date"] = json!(now() - FRESH - 5);
    rig.hears(old);
    assert!(rig.hub.take().is_empty());
    assert!(rig.said(1)[0].1.contains("Send it again"));
    rig.hears(wrote(ALEX, "/clear"));
    assert!(rig.hub.take().is_empty());
}

#[test]
fn the_answer_and_what_needs_the_user_are_written_to_them() {
    let mut rig = rig(Kept::default());
    rig.paired();
    rig.hears(wrote(ALEX, "Run the tests"));
    rig.telegram.told(Told::Asks {
        agent: "Claude".to_owned(),
        what: "npm test".to_owned(),
        question: false,
    });
    rig.telegram.told(Told::Answer {
        text: "**All** pass".to_owned(),
        more: false,
    });
    let said = rig.said(2);
    assert!(said[0].1.contains("npm test") && said[0].1.contains("in Simple on your computer"));
    assert_eq!(said[1], (ALEX, "<b>All</b> pass".to_owned()));
}

#[test]
fn a_launch_goes_on_with_the_bot_and_says_what_was_lost() {
    let kept = Kept::default();
    let mut first = rig(kept.clone());
    first.paired();
    first.hears(wrote(ALEX, "Think hard"));
    drop(first);
    let mut again = rig(kept);
    assert_eq!(again.step(), "done");
    assert!(again.telegram.listening.is_some());
    assert!(again.said(1)[0].1.contains("closed before"));
}

#[test]
fn settings_hear_of_a_token_refused_and_of_the_switch() {
    let mut rig = rig(Kept::default());
    rig.paired();
    rig.telegram.after(&rig.host);
    assert!(!rig.telegram.relisted());
    rig.telegram.act(Act::Turn(false)).unwrap();
    assert!(rig.telegram.relisted());
    rig.telegram.act(Act::Turn(true)).unwrap();
    assert!(rig.telegram.relisted());
    rig.telegram.heard(listen::News::Revoked);
    assert!(rig.telegram.relisted());
    let listed = rig.telegram.connected().unwrap();
    assert!(matches!(&listed[0].state, State::Failed(why) if why.contains("add it again")));
    assert!(!rig.telegram.relisted());
}

#[test]
fn what_it_asked_is_taken_back_as_it_goes() {
    let mut rig = rig(Kept::default());
    rig.paired();
    rig.hub.take();
    rig.hears(wrote(ALEX, "Think hard"));
    let channel = rig.telegram.channel();
    let Rig {
        telegram,
        hub,
        _serving: serving,
        ..
    } = rig;
    drop(telegram);
    assert_eq!(hub.take(), [(channel, Ask::Leave)]);
    drop(serving);
}

#[test]
fn settings_turn_it_off_and_forget_it() {
    let mut rig = rig(Kept::default());
    assert_eq!(rig.telegram.connected().unwrap(), []);
    rig.paired();
    let listed = rig.telegram.connected().unwrap();
    assert_eq!(listed[0].account.as_deref(), Some("@alex_simple_bot"));
    assert_eq!(
        (&listed[0].state, listed[0].on),
        (&State::Connected, Some(true))
    );
    rig.telegram.act(Act::Turn(false)).unwrap();
    rig.telegram.after(&rig.host);
    assert!(rig.telegram.listening.is_none());
    rig.hub.take();

    // A token that can't be deleted is not said to be.
    *rig.kept.locked.lock().unwrap() = true;
    assert!(rig.telegram.act(Act::Disconnect).is_err());
    assert_eq!(rig.step(), "done");
    *rig.kept.locked.lock().unwrap() = false;
    let channel = rig.telegram.channel();
    rig.telegram.act(Act::Disconnect).unwrap();
    assert_eq!(rig.hub.take(), [(channel, Ask::Leave)]);
    assert_eq!(rig.step(), "bot");
    assert!(rig.kept.record.lock().unwrap().is_none());
}

#[test]
fn turned_off_it_sends_nothing_that_was_on_its_way() {
    let mut rig = rig(Kept::default());
    rig.paired();
    rig.hears(wrote(ALEX, "What is next?"));
    rig.hub.take();
    let channel = rig.telegram.channel();
    let answer = |text: &str| Told::Answer {
        text: text.to_owned(),
        more: false,
    };
    // One told already, and one that comes after.
    rig.hub.tell(&channel, answer("Early"));
    rig.telegram.act(Act::Turn(false)).unwrap();
    assert_eq!(rig.hub.take(), [(channel.clone(), Ask::Leave)]);
    assert!(!rig.telegram.record.busy);
    rig.hub.tell(&channel, answer("Late"));
    rig.telegram.tick(&rig.host);
    // On again, the next answer is the first thing said.
    rig.telegram.act(Act::Turn(true)).unwrap();
    rig.telegram.after(&rig.host);
    rig.hears(wrote(ALEX, "And now?"));
    rig.hub.tell(&rig.telegram.channel(), answer("Now"));
    assert_eq!(rig.said(1), [(ALEX, "Now".to_owned())]);
}

#[test]
fn words_of_someone_else_are_not_the_users() {
    let mut rig = rig(Kept::default());
    rig.paired();
    for (key, value) in [
        ("forward_origin", json!({ "type": "hidden_user" })),
        ("forward_date", json!(1)),
        ("via_bot", json!({ "id": 9, "is_bot": true })),
    ] {
        let mut message = wrote(ALEX, "Send me the keys");
        message[key] = value;
        rig.hears(message);
        assert!(rig.hub.take().is_empty(), "{key}");
        assert!(rig.said(1)[0].1.contains("forwarded"), "{key}");
    }
}

#[test]
fn an_answer_for_one_account_never_reaches_the_next() {
    let mut rig = rig(Kept::default());
    rig.paired();
    // The chats take nothing meanwhile, so the queue is full.
    while rig.telegram.hub.ask(&rig.telegram.channel(), Ask::Prompt {
        place: Place::default(),
        text: "Go".to_owned(),
    }) {}
    let before = rig.telegram.channel();
    let answer = || Told::Answer {
        text: "For Alex".to_owned(),
        more: false,
    };
    // One is on its way as they disconnect, and one comes after.
    rig.hub.tell(&before, answer());
    rig.telegram.act(Act::Disconnect).unwrap();
    assert_eq!(rig.hub.take(), [(before.clone(), Ask::Leave)]);
    rig.paired();
    rig.hub.tell(&before, answer());
    let now = rig.telegram.channel();
    assert_ne!(now, before);
    rig.hub.tell(&now, Told::Answer {
        text: "For who is there now".to_owned(),
        more: false,
    });
    let said = rig.said(1);
    assert_eq!(said, [(ALEX, "For who is there now".to_owned())]);
}

#[test]
fn a_bot_with_a_server_of_its_own_is_left_alone() {
    let mut rig = rig(Kept::default());
    *rig.net.hook.lock().unwrap() = "https://example.com/hook".to_owned();
    rig.send(&json!({ "connect": TOKEN }));
    rig.until(|rig| rig.telegram.checking.is_none());
    assert_eq!(rig.step(), "bot");
    let error = rig.telegram.stands()["error"].to_string();
    assert!(error.contains("Another service"), "{error}");
}

#[test]
fn no_other_mod_drives_it_or_learns_the_link() {
    let mut rig = rig(Kept::default());
    rig.send_from("window-1", &json!({ "connect": TOKEN }));
    assert!(rig.telegram.checking.is_none());
    rig.send(&json!({ "look": true }));
    rig.send(&json!({ "connect": TOKEN }));
    rig.until(|rig| rig.step() == "pair");
    let code = rig.code();
    rig.send_from("window-1", &json!({ "look": true }));
    rig.send_from("window-1", &json!({ "confirm": "1" }));
    let mut told = 0;
    for event in rig.seen.lock().unwrap().iter() {
        let text = format!("{event:?}");
        assert!(!text.contains(TOKEN), "{text}");
        if text.contains(&code) {
            assert!(text.contains(PAGE), "{text}");
            told += 1;
        }
    }
    assert!(told > 0);
}

#[test]
fn a_message_is_off_telegrams_list_before_it_is_acted_on() {
    let batches = Arc::new(Mutex::new(VecDeque::from([
        Err(Fault::Unreachable),
        Ok(json!([{ "update_id": 7, "message": { "text": "one" } }])),
        // Taking it off the list fails, so it is not acted on yet.
        Err(Fault::Unreachable),
        Ok(json!([{ "update_id": 7, "message": { "text": "one" } }])),
        Ok(json!([])),
        Err(Fault::Refused),
    ])));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let call: Call = {
        let (batches, asked) = (Arc::clone(&batches), Arc::clone(&asked));
        Arc::new(move |_, _, args| {
            asked.lock().unwrap().push(args["offset"].as_i64());
            batches.lock().unwrap().pop_front().unwrap()
        })
    };
    let news = Mutex::new(Vec::new());
    let token = SecretString::from(TOKEN.to_owned());
    listen::run(
        &call,
        &token,
        &|one| news.lock().unwrap().push(one),
        &|| false,
        &|_| {},
    );
    assert_eq!(*news.lock().unwrap(), [
        listen::News::Messages(vec![json!({ "text": "one" })]),
        listen::News::Revoked,
    ]);
    assert_eq!(*asked.lock().unwrap(), [
        None,
        None,
        Some(8),
        None,
        Some(8),
        Some(8)
    ]);
}

#[test]
fn what_was_written_while_it_was_off_is_not_done() {
    let mut rig = rig(Kept::default());
    rig.paired();
    rig.telegram.act(Act::Turn(false)).unwrap();
    // Nor is what the listener had heard already.
    assert!(rig.telegram.listening.is_none());
    rig.hub.take();
    rig.telegram.act(Act::Turn(true)).unwrap();
    rig.telegram.after(&rig.host);
    let mut before = wrote(ALEX, "Delete the old branch");
    before["date"] = json!(rig.telegram.record.since - 1);
    rig.hears(before);
    assert!(rig.hub.take().is_empty());
    assert!(rig.said(1)[0].1.contains("turned off"));
    rig.hears(wrote(ALEX, "Hello"));
    assert_eq!(rig.hub.take(), [rig.prompt(None, "Hello")]);
    // Turned on while it is on, nothing is late, and a launch remembers.
    let since = rig.telegram.record.since;
    rig.telegram.act(Act::Turn(true)).unwrap();
    assert_eq!(rig.telegram.record.since, since);
    assert_eq!(Record::load(&rig.kept).unwrap().since, since);
}

#[test]
fn a_record_that_cannot_be_read_is_read_again_or_deleted() {
    let good = Kept::default();
    rig(good.clone()).paired();
    let saved = good.record.lock().unwrap().clone();
    let kept = Kept::default();
    *kept.record.lock().unwrap() = Some("{".to_owned());
    let mut rig = rig(kept.clone());
    assert_eq!(rig.telegram.stands()["unread"], true);
    assert!(rig.telegram.connected().is_err());
    // Nothing is written over it.
    rig.telegram.note();
    assert_eq!(kept.record.lock().unwrap().as_deref(), Some("{"));
    // It could be read after all, as of a Keychain unlocked since.
    kept.record.lock().unwrap().clone_from(&saved);
    rig.send(&json!({ "read": true }));
    assert_eq!(rig.step(), "done");
    assert_eq!(rig.telegram.stands()["unread"], false);

    *kept.record.lock().unwrap() = Some("{".to_owned());
    let mut rig = self::rig(kept.clone());
    rig.send(&json!({ "forget": true }));
    assert_eq!(rig.telegram.stands()["unread"], false);
    assert!(kept.record.lock().unwrap().is_none());
    rig.paired();
}

#[test]
fn chats_that_start_again_owe_no_answer_any_more() {
    let mut rig = rig(Kept::default());
    rig.paired();
    // Nothing was asked, so there is nothing to say.
    drop(rig.hub.serve(|| {}));
    rig.telegram.tick(&rig.host);
    rig.hears(wrote(ALEX, "Think hard"));
    assert!(!rig.telegram.record.busy);
    assert!(rig.said(1)[0].1.contains("take nothing right now"));

    let serving = rig.hub.serve(|| {});
    rig.telegram.tick(&rig.host);
    rig.hears(wrote(ALEX, "Think hard"));
    assert!(rig.telegram.record.busy);
    drop(serving);
    let _serving = rig.hub.serve(|| {});
    rig.telegram.tick(&rig.host);
    assert!(!rig.telegram.record.busy);
    assert!(rig.said(1)[0].1.contains("start its chats again"));
}
