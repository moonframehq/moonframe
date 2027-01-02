use {
    super::{sign_in::commands, *},
    crate::{
        Chat, Phase,
        tests::{Seen, chats, message, published, replies},
    },
    std::{fs, os::unix::fs::PermissionsExt as _, path::Path, sync::Mutex, thread, time::Instant},
};

const SETTINGS: &str = r#"{ "starters": ["shell"], "store": "STORE", "program": "PROGRAM" }"#;

/// A chat program that lists what `body` prints.
fn program(dir: &Path, body: &str) {
    let path = dir.join("sheprd-acp");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn set_up(dir: &Path, tools: Tools) -> (Chats, Handle, Seen) {
    let path = dir.join("sheprd-acp").display().to_string();
    let (chats, host, seen) = chats(dir, &SETTINGS.replace("PROGRAM", &path));
    lock(&chats.state).setup.tools = tools;
    // The look as it started had this computer's own.
    chats.look_for_agents(&host);
    (chats, host, seen)
}

fn tools(script: fn(Agent) -> Option<String>) -> Tools {
    Tools {
        script,
        signed_in: |_| false,
        login: |_, _, _, _| Err("no command".to_owned()),
        save_key: |_, _| Ok(()),
        used: Vec::new,
    }
}

/// `app.chat`, once `done` with it.
fn until(chats: &mut Chats, host: &Handle, seen: &Seen, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        chats.tick(host);
        let shared = published(seen);
        if done(&shared) {
            return shared;
        }
        assert!(Instant::now() < deadline, "{shared:#}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn say(chats: &mut Chats, host: &Handle, text: &str) {
    chats.receive(host, "shell", message(text));
}

use crate::Native as _;

#[test]
fn no_agent_is_told_from_not_being_able_to_tell() {
    for (body, looked, agents) in [
        (r#"echo '{"agents":[]}'"#, "ready", json!([])),
        ("exit 3", "failed", json!([])),
        (
            r#"echo '{"agents":[{"name":"claude","agent":"claude"}]}'"#,
            "ready",
            json!(["claude"]),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        program(dir.path(), body);
        let (mut chats, host, seen) = set_up(dir.path(), tools(|_| None));
        assert_eq!(published(&seen)["setup"]["looking"], true, "{body}");
        let shared = until(&mut chats, &host, &seen, |shared| {
            shared["setup"]["looked"].is_string()
        });
        assert_eq!(shared["setup"]["looked"], looked, "{body}");
        if body.contains("claude") {
            assert_eq!(shared["agents"].as_array().unwrap().len(), 1, "{shared:#}");
        } else {
            assert_eq!(shared["agents"], agents, "{body}");
        }
    }
}

#[test]
fn a_look_that_fails_forgets_no_agent() {
    let dir = tempfile::tempdir().unwrap();
    program(dir.path(), "[ \"$2\" = --json ] && exit 1; echo claude");
    let (mut chats, host, seen) = set_up(dir.path(), tools(|_| None));
    until(&mut chats, &host, &seen, |shared| {
        shared["agents"] == json!(["claude"])
    });
    program(dir.path(), "exit 1");
    say(&mut chats, &host, r#"{ "refresh": true }"#);
    let shared = until(&mut chats, &host, &seen, |shared| {
        shared["setup"]["looked"] == "failed"
    });
    assert_eq!(shared["agents"], json!(["claude"]));
}

#[test]
fn only_a_starter_sets_up() {
    let dir = tempfile::tempdir().unwrap();
    program(dir.path(), "exit 0");
    let (mut chats, host, seen) = set_up(dir.path(), tools(|_| Some("sleep 60".to_owned())));
    for action in ACTIONS {
        let ask = json!({ *action: "claude", "id": action, "method": "oauth" });
        chats.receive(&host, "window-1", message(&ask.to_string()));
    }
    let answers = replies(&seen);
    assert_eq!(answers.len(), ACTIONS.len());
    assert!(
        answers.iter().all(|answer| answer["ok"] == false),
        "{answers:?}"
    );
    let state = lock(&chats.state);
    assert!(state.setup.install.is_none() && state.setup.sign_in.is_none());
}

/// The recipe puts the program there that then finds the agent.
#[test]
fn an_installed_agent_is_found_and_its_sign_in_offered() {
    static DIR: Mutex<String> = Mutex::new(String::new());
    let dir = tempfile::tempdir().unwrap();
    *DIR.lock().unwrap() = dir.path().display().to_string();
    program(
        dir.path(),
        "[ \"$2\" = --json ] && exit 1; [ ! -e \"${0%/*}/there\" ] || echo claude",
    );
    let (mut chats, host, seen) = set_up(
        dir.path(),
        tools(|agent| {
            let dir = DIR.lock().unwrap().clone();
            (agent == Agent::Claude)
                .then(|| format!("echo 'SHEPRD_STEP:Unpacking…'; sleep 0.3; touch '{dir}/there'"))
        }),
    );
    until(&mut chats, &host, &seen, |shared| {
        shared["setup"]["installable"] == json!(["claude"])
    });
    say(&mut chats, &host, r#"{ "install": "codex", "id": "no" }"#);
    assert_eq!(replies(&seen)[0]["ok"], false);
    say(&mut chats, &host, r#"{ "install": "claude" }"#);
    // One at a time.
    say(&mut chats, &host, r#"{ "install": "claude", "id": "two" }"#);
    assert_eq!(replies(&seen)[2]["ok"], false);
    let shared = until(&mut chats, &host, &seen, |shared| {
        shared["setup"]["install"]["step"] == "Unpacking…"
    });
    assert_eq!(shared["setup"]["install"]["name"], "Claude");
    let shared = until(&mut chats, &host, &seen, |shared| {
        // Never an agent without what to do next.
        let found = shared["agents"] == json!(["claude"]);
        assert_eq!(found, shared["setup"]["sign_in"].is_object(), "{shared:#}");
        found
    });
    assert_eq!(shared["setup"]["install"], Value::Null);
    assert_eq!(shared["setup"]["sign_in"]["auth"]["status"], "signed_out");
    // "Not now".
    say(&mut chats, &host, r#"{ "cancel_sign_in": true }"#);
    assert_eq!(published(&seen)["setup"]["sign_in"], Value::Null);
}

#[test]
fn a_failed_install_says_why_and_can_be_tried_again() {
    for (script, why) in [
        (
            "echo curl: no network >&2; echo out; exit 6",
            "curl: no network",
        ),
        (
            "echo 'No binary for this Mac'; exit 1",
            "No binary for this Mac",
        ),
        ("exit 7", "The installer stopped"),
        // It worked, but nothing finds the agent.
        ("true", "can't be found here"),
    ] {
        static SCRIPT: Mutex<&str> = Mutex::new("");
        *SCRIPT.lock().unwrap() = script;
        let dir = tempfile::tempdir().unwrap();
        program(dir.path(), "exit 0");
        let (mut chats, host, seen) = set_up(
            dir.path(),
            tools(|_| Some((*SCRIPT.lock().unwrap()).to_owned())),
        );
        for _ in 0..2 {
            say(
                &mut chats,
                &host,
                r#"{ "install": "claude", "id": "again" }"#,
            );
            assert_eq!(replies(&seen).last().unwrap()["ok"], true);
            let shared = until(&mut chats, &host, &seen, |shared| {
                shared["setup"]["install"]["error"].is_string()
            });
            let error = shared["setup"]["install"]["error"].as_str().unwrap();
            assert!(error.contains(why), "{error}");
        }
        say(&mut chats, &host, r#"{ "cancel_install": true }"#);
        assert_eq!(published(&seen)["setup"]["install"], Value::Null);
    }
}

/// Whether the process whose id `file` holds runs.
fn runs(file: &Path) -> bool {
    let pid = fs::read_to_string(file).unwrap();
    crate::program::Process::of(pid.trim().parse().unwrap()).is_some()
}

#[test]
fn cancelling_or_quitting_ends_all_an_install_started() {
    static DIR: Mutex<String> = Mutex::new(String::new());
    for quits in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        *DIR.lock().unwrap() = dir.path().display().to_string();
        program(dir.path(), "exit 0");
        let (mut chats, host, seen) = set_up(
            dir.path(),
            tools(|_| {
                let dir = DIR.lock().unwrap().clone();
                Some(format!(
                    "sleep 60 & echo $! > '{dir}/pid'; echo SHEPRD_STEP:Waiting; wait"
                ))
            }),
        );
        say(&mut chats, &host, r#"{ "install": "claude" }"#);
        until(&mut chats, &host, &seen, |shared| {
            shared["setup"]["install"]["step"] == "Waiting"
        });
        let pid = dir.path().join("pid");
        assert!(runs(&pid));
        if quits {
            drop(chats);
        } else {
            say(&mut chats, &host, r#"{ "cancel_install": true }"#);
            assert_eq!(published(&seen)["setup"]["install"], Value::Null);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while runs(&pid) {
            assert!(Instant::now() < deadline, "it still runs, quits: {quits}");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Signs in as Claude's command does: a page, then a code to paste.
fn fake_login(
    agent: Agent,
    method: &str,
    cwd: &Path,
    _path: &OsStr,
) -> Result<auth::AuthRunner, String> {
    let mut command = std::process::Command::new("/bin/sh");
    command.current_dir(cwd).args([
        "-c",
        "echo 'Visit https://claude.ai/oauth/authorize?x=1'; echo 'Paste code here if prompted'; \
         read code; [ \"$code\" = right ] || { echo 'Wrong code'; exit 1; }",
    ]);
    auth::AuthRunner::spawn_command(agent, method, command, true, "claude")
        .map_err(|error| error.to_string())
}

#[test]
fn signing_in_shows_the_page_and_takes_its_code() {
    let dir = tempfile::tempdir().unwrap();
    program(dir.path(), "exit 0");
    let tools = Tools {
        login: fake_login,
        ..tools(|_| None)
    };
    let (mut chats, host, seen) = set_up(dir.path(), tools);
    for (code, error) in [("wrong", Some("Wrong code")), ("right", None)] {
        say(
            &mut chats,
            &host,
            r#"{ "sign_in": "claude", "method": "oauth", "id": "s" }"#,
        );
        assert_eq!(replies(&seen).last().unwrap()["pending"], true);
        let shared = until(&mut chats, &host, &seen, |shared| {
            shared["setup"]["sign_in"]["auth"]["paste"] == true
                && shared["setup"]["sign_in"]["auth"]["url"].is_string()
        });
        let auth = &shared["setup"]["sign_in"]["auth"];
        assert_eq!(auth["host"], "claude.ai");
        assert_eq!(auth["status"], "pending");
        say(
            &mut chats,
            &host,
            &format!(r#"{{ "sign_in_code": " {code} " }}"#),
        );
        let shared = until(&mut chats, &host, &seen, |shared| {
            shared["setup"]["sign_in"]["auth"]["status"] != "pending"
        });
        match error {
            Some(error) => assert_eq!(shared["setup"]["sign_in"]["auth"]["error"], error),
            None => assert_eq!(shared["setup"]["sign_in"], Value::Null),
        }
    }
    // Nobody waits for one now.
    say(
        &mut chats,
        &host,
        r#"{ "sign_in_code": "late", "id": "l" }"#,
    );
    assert_eq!(replies(&seen).last().unwrap()["ok"], false);
}

#[test]
fn a_key_is_saved_and_told_to_nobody() {
    static SAVED: Mutex<String> = Mutex::new(String::new());
    let dir = tempfile::tempdir().unwrap();
    program(dir.path(), "exit 0");
    let tools = Tools {
        save_key: |agent, key| {
            *SAVED.lock().unwrap() = format!("{} {key}", agent.name());
            Ok(())
        },
        ..tools(|_| None)
    };
    let (mut chats, host, seen) = set_up(dir.path(), tools);
    let mut ask = |key: &str| {
        let ask = json!({ "sign_in": "claude", "method": "api_key", "key": key, "id": "k" });
        say(&mut chats, &host, &ask.to_string());
        replies(&seen).last().unwrap()["ok"] == true
    };
    assert!(!ask(" ") && !ask("two\nlines") && !ask(&"x".repeat(5000)));
    assert_eq!(*SAVED.lock().unwrap(), "");
    assert!(ask(" sk-ant-secret "));
    assert_eq!(*SAVED.lock().unwrap(), "claude sk-ant-secret");
    lock(&chats.state).unsaved = true;
    chats.tick(&host);
    let told = format!("{:?}", seen.lock().unwrap());
    let kept = fs::read_to_string(dir.path().join("chats.json")).unwrap_or_default();
    assert!(!told.contains("sk-ant") && !kept.contains("sk-ant"));
}

/// A live chat whose agent wants a sign-in, in `state`.
fn asking(state: Value) -> Chat {
    let mut chat = Chat::starting("1".into(), "shell".into(), "claude".into(), "/".into());
    chat.phase = Phase::Live;
    let methods = serde_json::to_value(auth::methods_for(Agent::Claude)).unwrap();
    chat.transcript = Some(herdr_chat_protocol::Transcript {
        auth: serde_json::from_value(json!({
            "agent": "claude", "agent_name": "Claude", "methods": methods, "state": state,
        }))
        .unwrap(),
        ..Default::default()
    });
    chat
}

#[test]
fn a_chats_own_sign_in_is_shared_alike() {
    let auth = |state: Value| of_chat(&asking(state)).unwrap()["auth"].clone();
    let required = auth(json!({ "phase": "required", "message": "log in" }));
    assert_eq!(required, json!({ "status": "signed_out" }));
    let failed = auth(json!({ "phase": "failed", "message": "no" }));
    assert_eq!(failed["error"], "no");
    let progress = |rest: Value| {
        let mut state = json!({ "phase": "in_progress", "method_id": "oauth", "instructions": "" });
        for (key, value) in rest.as_object().unwrap() {
            state[key] = value.clone();
        }
        auth(state)
    };
    assert_eq!(progress(json!({}))["status"], "verifying");
    let device =
        progress(json!({ "url": "https://github.com/login/device", "user_code": "AB-CD" }));
    assert_eq!(
        (&device["code"], &device["host"]),
        (&json!("AB-CD"), &json!("github.com"))
    );
    // Whoever began with a key, the form for it is there.
    let key = progress(json!({ "method_id": "api_key", "expects_code": true }));
    assert_eq!(key["status"], "signed_out");
    // One that ended asks for nothing.
    let mut ended = asking(json!({ "phase": "required", "message": "" }));
    ended.phase = Phase::Ended("stopped".into());
    assert!(of_chat(&ended).is_none());
}

#[test]
fn a_chats_agent_is_signed_in_by_its_own_program() {
    use herdr_chat_protocol::Command;
    let chat = asking(json!({ "phase": "required", "message": "" }));
    let prompt = chat.transcript.as_ref().unwrap().auth.as_ref();
    let asked = |action: &str, message: Value| commands(action, &message, prompt);
    let start = |id: &str| Command::StartAuth {
        method_id: id.to_owned(),
    };
    let submit = |value: &str| Command::SubmitAuthCode {
        value: value.to_owned(),
    };
    assert_eq!(asked("sign_in", json!({ "method": "oauth" })).unwrap(), [
        start("oauth")
    ]);
    assert_eq!(
        asked("sign_in", json!({ "method": "api_key", "key": "k" })).unwrap(),
        [start("api_key"), submit("k")]
    );
    assert_eq!(
        asked("sign_in_code", json!({ "sign_in_code": "c" })).unwrap(),
        [submit("c")]
    );
    assert_eq!(asked("cancel_sign_in", json!({})).unwrap(), [
        Command::CancelAuth
    ]);
    assert!(asked("sign_in", json!({ "method": "other" })).is_err());
    assert!(commands("cancel_sign_in", &json!({}), None).is_err());
}

/// The recipes themselves are Sheprd's: only that they are used.
#[test]
fn what_needs_node_is_offered_where_it_is() {
    let own = Tools::default();
    let empty = OsStr::new("");
    let offered = installable_on(own, empty, true);
    assert!(offered.contains(&"claude"), "{offered:?}");
    assert!(offered.contains(&"codex"), "{offered:?}");
    assert!(!offered.contains(&"copilot"), "{offered:?}");
    assert!(installable_on(own, empty, false).contains(&"copilot"));
    let dir = tempfile::tempdir().unwrap();
    let npm = dir.path().join("npm");
    fs::write(&npm, "").unwrap();
    fs::set_permissions(&npm, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(installable_on(own, dir.path().as_os_str(), true).contains(&"copilot"));
}

#[test]
fn a_pending_provider_reload_supersedes_inventory_from_before_the_edit() {
    let mut setup = Setup::default();
    let stale = setup.look();
    let current = setup.look();
    assert!(setup.superseded(stale));
    assert!(!setup.looked(stale, Some(&[]), vec![]));
    assert!(setup.looking());
    assert!(setup.looked(current, Some(&["moltis".into()]), vec![]));
    assert!(!setup.looking());
    assert!(setup.superseded(current));
}
