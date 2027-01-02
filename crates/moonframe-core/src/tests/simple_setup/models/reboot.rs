use super::*;

fn open_saved(roots: &Roots, store: &Memory) -> Workspace {
    Workspace::open_with(roots.clone(), false, Some(Box::new(store.clone())))
}

fn live(ws: &mut Workspace) {
    publish(
        ws,
        json!(["moltis"]),
        ready(json!({})),
        json!([{
            "id":"c1","owner":"shell","cwd":"/mods/window-1","agent":"moltis",
            "session":"saved","status":"live","view":{"status":"idle","rows":[]}
        }]),
    );
}

fn prompt(ws: &mut Workspace, text: &str) -> Data {
    heard(ws)
        .into_iter()
        .find(|msg| msg.get("prompt") == Some(&text.into()))
        .unwrap()
}

fn no_send(ws: &mut Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    for (provider, from, msg) in ws.take_outbox() {
        if provider != "chat" || from != TALK {
            continue;
        }
        for key in ["prompt", "answer", "start", "send_now"] {
            assert!(msg.get(key).is_none(), "{msg:?}");
        }
    }
}

#[test]
fn an_unacknowledged_prompt_is_recovered_only_by_choice_and_acknowledged_prompts_stay_sent() {
    let (_dir, ws) = simple();
    let roots = ws.roots().clone();
    drop(ws);
    let store = Memory::default();
    let mut ws = open_saved(&roots, &store);
    inventory(&mut ws, true);
    ws.send(TALK, TALK, data(&json!({"pick_agent":"moltis"})));
    ws.send(TALK, TALK, data(&json!({"msg":"send","value":"First"})));
    ws.send(
        "provider:chat",
        TALK,
        data(&json!({"reply":"agent-chat-start","ok":true,"chat":"c1","cwd":"/mods/window-1"})),
    );
    let first = prompt(&mut ws, "First");
    let Some(Data::String(id)) = first.get("id") else {
        panic!()
    };
    ws.send(
        "provider:chat",
        TALK,
        data(&json!({"reply":id.to_string(),"ok":true,"action":"prompt"})),
    );
    live(&mut ws);
    ws.send(
        TALK,
        TALK,
        data(&json!({"msg":"send","value":"Lost receipt"})),
    );
    let second = prompt(&mut ws, "Lost receipt");
    assert_ne!(first.get("id"), second.get("id"));
    ws.send(
        TALK,
        TALK,
        data(&json!({"msg":"draft","value":"My newer draft"})),
    );
    ws.flush();
    drop(ws);
    let mut ws = open_saved(&roots, &store);
    live(&mut ws);
    no_send(&mut ws);
    let view = drawn(&ws, TALK);
    assert!(view.contains("My newer draft") && view.contains("Delivery unconfirmed"));
    ws.send(TALK, TALK, data(&json!({"msg":"draft","value":""})));
    ws.send(
        "provider:chat",
        "shell",
        data(&json!({"reply":"open-past:c1","ok":true,"chat":"c1"})),
    );
    let restored = press(&mut ws, TALK, "Restore draft");
    assert!(!restored.iter().any(|m| m.get("prompt").is_some()));
    let view = drawn(&ws, TALK);
    assert!(view.contains("Lost receipt") && !view.contains("Delivery unconfirmed"));
    ws.send(TALK, TALK, "send-draft".into());
    let sent = prompt(&mut ws, "Lost receipt");
    assert_eq!(sent.get("chat"), Some(&"c1".into()));
    assert_eq!(sent.get("typed"), Some(&Data::Bool(false)));
}

#[test]
fn waiting_first_prompt_becomes_a_draft_without_restoring_credentials_or_login_fields() {
    let (_dir, ws) = simple();
    let roots = ws.roots().clone();
    drop(ws);
    let store = Memory::default();
    let mut ws = open_saved(&roots, &store);
    open(&mut ws, true);
    ws.send(TALK, TALK, data(&json!({"pick_agent":"moltis"})));
    ws.send(
        TALK,
        TALK,
        data(&json!({"msg":"send","value":"Not started yet"})),
    );
    assert!(heard(&mut ws).iter().any(|m| m.get("start").is_some()));
    press(&mut ws, PAGE, "Add provider");
    field(&mut ws, "key", "sample-sensitive-key");
    ws.flush();
    assert!(!format!("{:?}", store.0.borrow().0).contains("sample-sensitive-key"));
    ws.send(PAGE, PAGE, data(&json!({"kind":"openai-codex"})));
    let manual = request(
        press(&mut ws, PAGE, "Sign in with paste-back"),
        "oauth_manual",
    );
    let Some(Data::String(id)) = manual.get("ticket") else {
        panic!()
    };
    respond(
        &mut ws,
        &manual,
        json!({"event":"login","url":"https://example.invalid/login-state-marker","code":"","expires_in":240}),
    );
    let form = format!("{PAGE}/sign-in#{id}");
    ws.send(&form,&form,data(&json!({"field":"code","value":"https://example.invalid/callback-marker","secret":true})));
    ws.flush();
    let persisted = format!("{:?}", store.0.borrow().0);
    assert!(persisted.contains("Not started yet"));
    for marker in [
        "sample-sensitive-key",
        "login-state-marker",
        "callback-marker",
    ] {
        assert!(!persisted.contains(marker));
    }
    drop(ws);
    let mut ws = open_saved(&roots, &store);
    inventory(&mut ws, true);
    no_send(&mut ws);
    assert!(drawn(&ws, TALK).contains("Not started yet"));
    ws.send(TALK, TALK, "send-draft".into());
    assert!(
        heard(&mut ws)
            .iter()
            .any(|m| m.get("start") == Some(&"moltis".into()))
    );
}

#[test]
fn paths_and_bangs_with_files_recover_as_prompts() {
    for text in ["/usr/bin/env is missing", "! attached text"] {
        let (_dir, mut ws) = simple();
        inventory(&mut ws, true);
        ws.send(TALK, TALK, data(&json!({"pick_agent":"moltis"})));
        ws.send(
            TALK,
            TALK,
            data(&json!({"drop":true,"paths":["/tmp/notes.txt"]})),
        );
        ws.send(TALK, TALK, data(&json!({"msg":"send","value":text})));
        ws.send(
            "provider:chat",
            TALK,
            data(&json!({"reply":"agent-chat-start","ok":true,"chat":"c1","cwd":"/mods/window-1"})),
        );
        let first = prompt(&mut ws, text);
        let Some(Data::String(id)) = first.get("id") else {
            panic!()
        };
        assert!(id.starts_with("prompt-"));
        ws.send(
            "provider:chat",
            TALK,
            data(&json!({"reply":id.to_string(),"ok":false,"error":"offline"})),
        );
        live(&mut ws);
        press(&mut ws, TALK, "Restore draft");
        ws.send(TALK, TALK, "send-draft".into());
        let again = prompt(&mut ws, text);
        assert_eq!(again.get("files"), Some(&data(&json!(["/tmp/notes.txt"]))));
        assert_eq!(again.get("typed"), Some(&Data::Bool(false)));
    }
}
