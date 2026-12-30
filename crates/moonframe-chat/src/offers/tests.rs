use {super::*, serde_json::json};

fn select(id: &str, category: &str, choices: &[&str], current: &str) -> Value {
    let choices: Vec<Value> = choices
        .iter()
        .map(|id| json!({ "id": id, "name": id.to_uppercase() }))
        .collect();
    json!({
        "id": id, "name": id, "category": category,
        "kind": { "type": "select", "choices": choices, "current": current },
    })
}

fn listed() -> String {
    json!({ "agents": [
        {
            "agent": "claude",
            "modes": {
                "available": [{ "id": "default", "name": "Ask" }, { "id": "plan", "name": "Plan" }],
                "current": "default",
            },
            "options": [
                select("effort", "thought_level", &["low", "high"], "low"),
                { "id": "from-a-later-version" },
                select("model", "model", &["opus", "haiku"], "opus"),
                { "id": "fast", "name": "Fast", "category": "model_config",
                  "kind": { "type": "toggle", "current": false } },
                select("style", "other", &["plain"], "plain"),
            ],
            "picked": { "agent": "claude", "options": [
                { "id": "model", "value": { "type": "choice", "id": "haiku" } },
                { "id": "effort", "value": { "type": "choice", "id": "gone" } },
            ] },
        },
        { "agent": "pi" },
    ] })
    .to_string()
}

#[test]
fn each_agent_offers_its_pickers_as_the_user_last_left_them() {
    let offers = parse(&listed());
    let controls = controls(&offers);
    let claude = &controls["claude"];
    assert_eq!(claude["name"], "Claude");
    assert_eq!(claude["mode"]["current"], "default");
    assert_eq!(claude["mode"]["send"], "mode");
    assert_eq!(claude["model"]["current_name"], "HAIKU");
    // A last pick the agent no longer offers leaves its own.
    assert_eq!(claude["effort"]["current"], "low");
    let settings = claude["settings"].as_array().unwrap();
    assert!(settings.iter().any(|setting| setting["id"] == "fast"));
    assert!(settings.iter().all(|setting| setting["id"] != "style"));
    // An agent that never ran is offered without pickers.
    assert_eq!(controls["pi"]["model"], Value::Null);
    assert!(controls["pi"]["name"].is_string());
}

#[test]
fn an_older_program_names_its_agents_alone() {
    let names: Vec<String> = parse("claude\n  codex \n\n")
        .into_iter()
        .map(|offer| offer.agent)
        .collect();
    assert_eq!(names, ["claude", "codex"]);
}

#[test]
fn a_start_carries_its_picks_and_the_last_ones_model_first() {
    let offers = parse(&listed());
    let encoded = |start: Value| settings(&start, "claude", &offers).unwrap();
    // Nothing picked: the program puts the last picks in itself.
    assert_eq!(encoded(json!({ "start": "claude" })), None);
    assert_eq!(encoded(json!({ "start": "", "auto_accept": false })), None);

    let start = json!({
        "start": "claude", "mode": "plan", "auto_accept": true,
        "settings": { "effort": "high", "fast": true, "unknown": "x" },
    });
    let sent = Settings::decode(&encoded(start).unwrap()).unwrap();
    assert_eq!(sent.agent, "claude");
    assert_eq!(sent.mode.as_deref(), Some("plan"));
    assert!(sent.auto_accept);
    let ids: Vec<&str> = sent.options.iter().map(|set| set.id.as_str()).collect();
    assert_eq!(ids, ["model", "fast", "effort", "unknown"]);
    assert_eq!(sent.options[0].value, OptionValue::Choice {
        id: "haiku".to_owned()
    });
    assert!(settings(&json!({ "settings": { "effort": 3 } }), "claude", &offers).is_err());
}

/// The whole way: the program lists an agent's models, a start picks one,
/// and the program gets it, also when the chat that failed is resumed, but
/// not for a session it continues.
#[cfg(unix)]
#[test]
fn a_started_program_is_given_the_picked_settings() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("chat-peer");
    let script = format!(
        "#!/bin/sh\ncase \"$1\" in\n agents) echo '{}' ;;\n *) echo \"[$SHEPRD_CHAT_SETTINGS]\" >>given; exit 1 ;;\nesac\n",
        listed()
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let options = json!({ "starters": ["chat"], "program": program, "cwd": dir.path(),
        "store": dir.path().join("store.json") });
    let (host, seen) = crate::tests::host(&options.to_string(), dir.path());
    let mut chats = Chats::default();
    chats.isolated = true;
    moonframe_providers::Native::start(&mut chats, &host).unwrap();
    let until = |chats: &mut Chats, done: &dyn Fn(&Value) -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            moonframe_providers::Native::tick(chats, &host);
            let published = crate::tests::published(&seen);
            if done(&published) {
                return published;
            }
            assert!(std::time::Instant::now() < deadline, "{published}");
            thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    let offered = until(&mut chats, &|published| {
        published["controls"]["claude"].is_object()
    });
    assert_eq!(offered["agents"], json!(["claude", "pi"]));
    let send = |chats: &mut Chats, text: Value| {
        let message = moonframe_providers::from_json(&text).unwrap();
        moonframe_providers::Native::receive(chats, &host, "chat", message);
    };
    let failed = |published: &Value| published["chats"][0]["status"] == "failed";
    send(
        &mut chats,
        json!({ "start": "claude", "settings": { "model": "opus" } }),
    );
    let chat = until(&mut chats, &failed)["chats"][0]["id"].clone();
    send(&mut chats, json!({ "resume": chat }));
    until(&mut chats, &failed);
    send(
        &mut chats,
        json!({ "start": "claude", "load": "session", "mode": "plan" }),
    );
    until(&mut chats, &failed);
    let given = std::fs::read_to_string(dir.path().join("given")).unwrap();
    let given: Vec<&str> = given.lines().collect();
    assert!(
        given[0].contains(r#"{"type":"choice","id":"opus"}"#),
        "{}",
        given[0]
    );
    assert_eq!(given, [given[0], given[0], "[]"]);
}

#[test]
fn a_chat_nobody_picked_a_mode_for_is_one_that_asks() {
    let start = |offers: &Value, agent: &str| {
        let mut start = json!({ "start": agent });
        ask_first(&mut start, agent, &parse(&offers.to_string()))
            .then(|| (start["mode"].clone(), start["settings"].clone()))
    };
    let mode = |id: &str| Some((json!(id), Value::Null));
    // Codex as it is: its own default keeps what the user's settings say.
    let modes = |agent: &str, ids: &[&str]| {
        let available: Vec<Value> = ids
            .iter()
            .map(|id| json!({ "id": id, "name": id }))
            .collect();
        json!({ "agents": [{ "agent": agent, "modes": {
            "available": available, "current": ids[0],
        } }] })
    };
    let codex = modes("codex", &["configured", "read-only", "auto", "full-access"]);
    assert_eq!(start(&codex, "codex"), mode("read-only"));
    let claude = modes("claude", &["bypassPermissions", "acceptEdits", "default"]);
    assert_eq!(start(&claude, "claude"), mode("default"));
    assert_eq!(start(&modes("codex", &["configured"]), "codex"), None);
    // One that edits unasked is only ever the user's own pick.
    assert_eq!(start(&modes("codex", &["auto"]), "codex"), None);
    assert_eq!(start(&modes("pi", &["default"]), "pi"), None);

    // One that has them as a setting, last left in what never asks.
    let picked = json!({ "id": "access", "value": { "type": "choice", "id": "full-access" } });
    let offers = json!({ "agents": [{
        "agent": "codex",
        "options": [select("access", "mode", &["full-access", "read-only"], "full-access")],
        "picked": { "agent": "codex", "options": [picked] },
    }] });
    let asked = json!({ "access": "read-only" });
    assert_eq!(start(&offers, "codex"), Some((Value::Null, asked.clone())));
    // It is what the program is given, in place of the last pick.
    let given = json!({ "settings": asked });
    let given = settings(&given, "codex", &parse(&offers.to_string())).unwrap();
    let given = given.unwrap();
    assert!(
        given.contains("read-only") && !given.contains("full-access"),
        "{given}"
    );

    // Before they ever ran.
    let none = json!({ "agents": [] });
    assert_eq!(start(&none, "claude"), mode("default"));
    assert_eq!(start(&none, "codex"), mode("read-only"));
    assert_eq!(start(&none, "pi"), None);
    assert_eq!(start(&none, "opencode"), None);
}
