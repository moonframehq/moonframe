use {
    super::*,
    crate::tests::{Seen, chats, message, published, replies},
    moonframe_providers::Native as _,
};

const SETTINGS: &str =
    r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#;

fn start(chats: &mut Chats, host: &Handle, seen: &Seen, rest: &str) -> String {
    let start = format!(r#"{{ "start": "claude"{rest} }}"#);
    chats.receive(host, "chat", message(&start));
    let answer = replies(seen).pop().unwrap();
    answer["chat"].as_str().unwrap().to_owned()
}

fn listed(seen: &Seen) -> Vec<String> {
    let chats = published(seen)["chats"].as_array().unwrap().clone();
    let id = |chat: &Value| chat["id"].as_str().unwrap().to_owned();
    chats.iter().map(id).collect()
}

#[test]
fn a_quiet_chat_ends_with_the_window_that_started_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = chats(dir.path(), SETTINGS);
    let seen_by_all = start(&mut chats, &host, &seen, "");
    let quiet = start(&mut chats, &host, &seen, r#", "quiet": true"#);
    let closed = r#"{ "closed": true, "auto_hold": true }"#;
    // Neither a mod that says so nor another window ends it.
    chats.receive(&host, "chat", message(closed));
    chats.end_quiet(&host, Some(2).into());
    chats.receive(&host, "chat", message("{}"));
    assert_eq!(listed(&seen), [quiet, seen_by_all.clone()]);
    // Never prompted, it had nothing to say it was over.
    chats.receive(&host, "", message(r#"{ "closed": true }"#));
    assert_eq!(listed(&seen), [seen_by_all]);
}

#[test]
fn a_quiet_chat_an_app_left_ends_at_the_next_launch() {
    let dir = tempfile::tempdir().unwrap();
    let here = Tie::to(Some(1).into()).record();
    let mut gone = here.clone();
    gone["app"]["born"] = json!("another day");
    let saved = [
        ("1000-1", here),
        ("1000-2", gone),
        ("1000-3", json!({})),
        ("1000-4", Value::Null),
    ]
    .map(|(id, quiet)| {
        json!({ "id": id, "owner": "chat", "agent": "claude", "cwd": "/", "quiet": quiet })
    });
    let store = dir.path().join("chats.json");
    std::fs::write(&store, json!({ "chats": saved }).to_string()).unwrap();
    for _ in 0..2 {
        // A reload of the provider leaves the window that hears the first.
        let (mut chats, host, seen) = chats(dir.path(), SETTINGS);
        assert_eq!(listed(&seen), ["1000-1", "1000-4"]);
        chats.receive(&host, "chat", message("{}"));
        let kept = std::fs::read_to_string(&store).unwrap();
        assert!(
            !kept.contains("1000-2") && !kept.contains("1000-3"),
            "{kept}"
        );
    }
    let (mut chats, host, seen) = chats(dir.path(), SETTINGS);
    chats.end_quiet(&host, Some(1).into());
    chats.receive(&host, "chat", message("{}"));
    assert_eq!(listed(&seen), ["1000-4"]);
}

#[test]
fn a_close_is_answered_though_the_history_let_the_chat_go_meanwhile() {
    let dir = tempfile::tempdir().unwrap();
    let settings = SETTINGS.replacen('{', r#"{ "history": true,"#, 1);
    let (mut chats, host, seen) = chats(dir.path(), &settings);
    let close = json!({ "close": "1000-1", "id": "mine" });
    let ask = crate::history::Ask::of(&host, ("chat", "chat"), "close", &close);
    chats.end(&host, "1000-1", Some(ask));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !replies(&seen)
        .iter()
        .any(|answer| answer["reply"] == "mine")
    {
        assert!(std::time::Instant::now() < deadline, "no answer");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn only_a_chat_on_this_computer_is_quiet() {
    let asked = |message: Value| Tie::asked(&message, Origin::default());
    for plain in [
        json!({}),
        json!({ "quiet": null }),
        json!({ "quiet": false, "host": "a" }),
    ] {
        assert_eq!(asked(plain), Ok(None));
    }
    assert!(asked(json!({ "quiet": true })).unwrap().is_some());
    assert!(asked(json!({ "quiet": true, "host": "mini" })).is_err());
    assert!(asked(json!({ "quiet": "yes" })).is_err());
}

/// A crashed program leaves its socket, and its number to any other.
#[cfg(unix)]
#[test]
fn the_next_launch_ends_only_the_program_it_was() {
    let mut command = std::process::Command::new("sleep");
    crate::program::apart(command.arg("60"));
    let mut child = command.spawn().unwrap();
    let program = Process::of(child.id()).unwrap();
    let left = |born: &str| {
        let program = json!({ "pid": program.pid, "born": born });
        [json!({ "id": "1000-1", "pid": child.id(), "quiet": { "program": program } })]
    };
    let (other, same) = (left("another day"), left(&program.born));
    end_left(&other);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(child.try_wait().unwrap().is_none(), "ended another's");
    end_left(&same);
    assert!(!child.wait().unwrap().success());
}
