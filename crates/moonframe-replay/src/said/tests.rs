use {super::*, std::time::Duration};

const CUTS: Cut = Cut {
    last: |_, text| Some(text.to_uppercase()),
    reply: |text| (!text.is_empty()).then(|| text.to_owned()),
};
const SECOND: Duration = Duration::from_secs(1);

/// What a chat's history holds.
struct Kept(Vec<(By, String)>);

impl Kept {
    fn answers(answers: &[&str]) -> Self {
        let answers = answers.iter().map(|text| (By::Agent, (*text).to_owned()));
        Self(answers.collect())
    }
}

impl Texts for Kept {
    fn find(&self, chat: &str, by: By, mark: &Mark) -> Option<&str> {
        let mut texts = self.0.iter().filter(|_| chat == "c");
        texts
            .find(|(who, text)| *who == by && mark.is_of(text))
            .map(|(_, text)| text.as_str())
    }
}

fn chats(text: &str, streaming: bool) -> Value {
    json!({ "chats": [{ "id": "c", "view": {
        "last": text.to_uppercase(), "reply": text, "rows": [
            { "type": "answer", "key": "1", "text": text, "streaming": streaming },
        ],
    } }] })
}

fn text(chats: &Value) -> &str {
    chats
        .pointer("/chats/0/view/rows/0/text")
        .unwrap()
        .as_str()
        .unwrap()
}

/// A log of one answer as it showed at each time.
fn log(shown: &[(u64, &str, bool)]) -> (Said, Vec<Value>) {
    let mut said = Said::new(SECOND);
    let mut log = Vec::new();
    for (at, text, streaming) in shown {
        let mut value = chats(text, *streaming);
        take_out(&mut value, CUTS);
        said.note(*at, &mut value);
        log.push(value);
    }
    (said, log)
}

fn at(said: &Said, at: u64, value: &Value) -> (String, Back) {
    let mut value = value.clone();
    let back = said.put_back(at, &mut value, CUTS);
    (text(&value).to_owned(), back)
}

const FOUND: Back = Back { missing: 0 };

#[test]
fn an_answer_comes_in_again_without_its_text_in_the_log() {
    let whole = "The sky is blué.";
    let (mut said, log) = log(&[(0, "Th", true), (1000, "The ", true), (2000, whole, false)]);
    for value in &log {
        assert!(!value.to_string().to_lowercase().contains("th"), "{value}");
    }
    said.resolve(&Kept::answers(&["The sky is red.", whole]));
    assert_eq!(at(&said, 500, &log[0]), ("The".to_owned(), FOUND));
    assert_eq!(at(&said, 1500, &log[1]), ("The sky is".to_owned(), FOUND));
    assert_eq!(at(&said, 2000, &log[2]), (whole.to_owned(), FOUND));
    let mut value = log[2].clone();
    said.put_back(2000, &mut value, CUTS);
    let view = &value["chats"][0]["view"];
    assert_eq!(view["reply"], whole);
    assert_eq!(view["last"], whole.to_uppercase());
}

#[test]
fn a_message_deleted_from_the_history_is_gone() {
    let (mut said, log) = log(&[(0, "The sky is blue.", false)]);
    said.resolve(&Kept::answers(&["The sky is red."]));
    assert_eq!(
        at(&said, 0, &log[0]),
        (put_back::GONE.to_owned(), Back { missing: 1 })
    );
}

#[test]
fn an_answer_never_seen_whole_is_found_by_all_that_showed() {
    let begins = "The same forty characters begin both of these, ";
    let (one, two) = (format!("{begins}one."), format!("{begins}two."));
    let seen = format!("{begins}tw");
    let (mut said, log) = log(&[(0, &seen, true)]);
    said.resolve(&Kept::answers(&[&one, &two]));
    assert_eq!(at(&said, 0, &log[0]), (seen, FOUND));
}

#[test]
fn a_question_and_an_answer_of_the_same_words_are_not_confused() {
    let mut kept = Kept::answers(&["Yes"]);
    kept.0.insert(0, (By::User, "Yes, both".to_owned()));
    let mark = Mark::of(By::Agent, "Yes", true);
    assert_eq!(kept.find("c", By::Agent, &mark), Some("Yes"));
    assert_eq!(kept.find("c", By::User, &mark), Some("Yes, both"));
}

#[test]
fn an_answer_cut_to_its_end_or_beginning_shows_cut_again() {
    let whole = "All of a long ansẃer. ".repeat(40);
    let tail = format!("…{}", last(&whole, 300).unwrap());
    let head = format!("{}…", first(&whole, 30).unwrap());
    // Seen whole, then only its end once another chat is open.
    let (mut said, log) = log(&[(0, &whole, false), (100, &tail, false), (200, &head, false)]);
    said.resolve(&Kept::answers(&["Another.", &whole]));
    assert_eq!(at(&said, 0, &log[0]), (whole.clone(), FOUND));
    assert_eq!(at(&said, 100, &log[1]), (tail, FOUND));
    assert_eq!(at(&said, 200, &log[2]), (head, FOUND));
}

#[test]
fn a_pause_before_more_of_an_answer_stays_a_pause() {
    let whole = "Let me look. Found it.";
    let (mut said, log) = log(&[(0, "Let me look.", true), (60_000, whole, false)]);
    said.resolve(&Kept::answers(&[whole]));
    assert_eq!(at(&said, 58_000, &log[0]).0, "Let me look.");
    assert_eq!(at(&said, 59_500, &log[0]).0, "Let me look. Foun");
    assert_eq!(said.coming(), [(59_000, 60_000)]);
}

#[test]
fn what_an_agent_thought_ran_and_asked_is_not_in_the_log() {
    let secret = "hunter2";
    let mut value = json!({
        "chats": [{ "id": "c", "title": "A trip", "transcript": { "entries": [secret] }, "view": {
            "last": secret,
            "message": secret,
            "plan": { "items": [{ "text": secret, "status": "done" }], "current": secret },
            "permissions": [{ "id": 1, "title": secret, "options": [{ "id": "a", "name": secret }] }],
            "queue": [{ "id": "q", "text": secret }],
            "subagents": [{ "call_id": "s", "label": secret, "status": "running" }],
            "rows": [
                { "type": "thought", "key": "1", "text": secret, "gist": secret },
                { "type": "shell", "key": "2", "command": secret, "output": secret, "state": "done" },
                { "type": "notice", "key": "3", "level": "error", "text": secret, "details": secret },
                { "type": "new kind", "key": "4", "words": secret },
                { "type": "turn", "key": "5", "end": "done", "text": "Worked 1m 12s" },
                { "type": "tools", "key": "6", "title": secret, "count": 1, "current": secret,
                  "files": [{ "path": "a.rs", "added": 2 }], "items": [
                    { "type": "thought", "key": "7", "text": secret, "gist": secret },
                    { "type": "tool", "id": "8", "kind": "execute", "title": secret, "detail": secret },
                ] },
                { "type": "tools", "key": "9", "title": "Read 2 files", "count": 2, "items": [] },
            ],
        } }],
        "history": { "rows": [{ "chat": "d", "title": "Older", "reply": secret }] },
        "hosts": [{ "chats": [{ "view": { "rows": [{ "type": "answer", "text": secret }] } }] }],
    });
    take_out(&mut value, CUTS);
    assert!(!value.to_string().contains(secret), "{value:#}");
    let rows = &value["chats"][0]["view"]["rows"];
    assert_eq!(rows[4]["text"], "Worked 1m 12s");
    assert_eq!(rows[5]["title"], "Ran a command");
    assert_eq!(rows[5]["files"][0]["path"], "a.rs");
    assert_eq!(rows[6]["title"], "Read 2 files");
}

#[test]
fn only_more_of_an_answer_is_told_from_anything_else() {
    let marked = |text: &str, streaming| {
        let mut value = chats(text, streaming);
        take_out(&mut value, CUTS);
        value
    };
    let one = marked("One", true);
    assert!(only_more(&one, &marked("One two", true)));
    assert!(!only_more(&one, &marked("One two", false)));
    let mut other = marked("One two", true);
    other["chats"][0]["id"] = "d".into();
    assert!(!only_more(&one, &other));
}

#[test]
fn what_nobody_knows_of_is_left_out() {
    let secret = "hunter2";
    let mut value = json!({
        "auto": { "window-1": { "state": "stopped", "step": secret, "why": secret } },
        "setup": { "sign_in": { "code": secret } },
        "new field": [secret],
        "cwd": "/home/me",
        "chats": [{
            "id": "c", "error": secret, "sign_in": { "code": secret }, "new field": secret,
            "host": { "id": "h", "name": "Studio", "mod": "window-1", "tools": {
                "error": secret, "asks": [{ "id": "1", "command": secret }],
            } },
            "view": { "status": "idle", "new field": { "text": secret }, "rows": [] },
        }],
    });
    take_out(&mut value, CUTS);
    assert!(!value.to_string().contains(secret), "{value:#}");
    assert_eq!(value["auto"]["window-1"]["state"], "stopped");
    assert_eq!(value["cwd"], "/home/me");
    assert_eq!(value["chats"][0]["host"]["name"], "Studio");
    assert_eq!(value["chats"][0]["view"]["status"], "idle");
}
