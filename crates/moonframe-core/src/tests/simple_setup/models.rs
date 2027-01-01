//! Real Simple page and composer with an offline provider inbox.
use super::*;

// keep-sorted start
mod accounts;
mod reboot;
// keep-sorted end

const PAGE: &str = "settings-models/simple-models#page";
const CARD: &str = "shell/agent-chat#talk-1/agent-setup#models";

fn inventory(ws: &mut Workspace, configured: bool) {
    inventory_with_default(ws, configured.then_some(("left", "A · same")));
}

fn inventory_with_default(ws: &mut Workspace, choice: Option<(&str, &str)>) {
    let model = choice.map(|(id, name)| {
        json!({"current":id,"current_name":name,"id":"model","choices":[
            {"id":"left","name":"A · same"},{"id":"right","name":"B · same"}
        ]})
    });
    ws.set_host(
        "chat",
        data(&json!({
            "available":true, "default":"codex","agents":["codex","moltis"],"cwd":"/mods",
            "controls":{"codex":{"name":"Codex"},"moltis":{"name":"Lumen","model":model}},
            "chats":[], "hosts":[], "setup":ready(json!({}))
        })),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn request(sent: Vec<Data>, op: &str) -> Data {
    sent.into_iter()
        .find_map(|msg| {
            let request = msg.get("models")?;
            (request.get("op") == Some(&op.into())).then(|| request.clone())
        })
        .unwrap_or_else(|| panic!("no {op} request"))
}

fn respond(ws: &mut Workspace, request: &Data, event: Value) {
    let Data::Map(mut reply) = data(&event) else {
        panic!()
    };
    reply.insert("ticket".into(), request.get("ticket").unwrap().clone());
    ws.send("provider:chat", PAGE, Data::Map(reply));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn loaded(ws: &mut Workspace, request: &Data, configured: bool) {
    let providers = if configured {
        json!([{"id":"p","kind":"custom","alias":"A","endpoint":"http://localhost/v1",
        "enabled":true,"ready":true,"has_key":true,"manual":["same"],"models":[
            {"id":"same","enabled":true,"status":"untested","choice":"left","favorite":false},
            {"id":"other","enabled":true,"status":"supported","choice":"right","favorite":false}
        ]}])
    } else {
        json!([])
    };
    respond(
        ws,
        request,
        json!({"event":"result","snapshot":{
            "revision":7,"default_choice":"left", "providers":providers,
            "catalog":[
                {"kind":"custom","name":"OpenAI compatible","endpoint":"","auth":"optional_key","available":true},
                {"kind":"openai-codex","name":"Codex","endpoint":"https://example.invalid/v1","auth":"oauth","available":true},
                {"kind":"github-copilot","name":"GitHub","endpoint":"https://example.invalid/v1","auth":"oauth","available":true}
            ]
        }}),
    );
}

fn open(ws: &mut Workspace, configured: bool) {
    inventory(ws, configured);
    assert!(ws.shipped_module("settings-models"));
    let ticket = request(heard(ws), "snapshot");
    loaded(ws, &ticket, configured);
}

fn field(ws: &mut Workspace, field: &str, value: &str) {
    ws.send(PAGE, PAGE, data(&json!({"field":field,"value":value})));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn old_helpers_keep_the_external_agents_and_never_see_a_provider_request() {
    let (_user, mut ws) = simple();
    publish(&mut ws, json!(["codex"]), ready(json!({})), json!([]));
    assert!(drawn(&ws, "settings-models").contains("update sheprd-acp"));
    assert!(ws.slot(PAGE).is_none());
    assert!(!heard(&mut ws).iter().any(|msg| msg.get("models").is_some()));
    assert!(ws.slot(CARD).is_none());
}

#[test]
fn the_composer_shows_lumen_for_a_legacy_agent_offer() {
    let (_dir, mut ws) = simple();
    ws.set_host(
        "chat",
        data(&json!({
            "available":true,"default":"moltis","agents":["codex","moltis"],"cwd":"/mods",
            "controls":{"codex":{"name":"Codex"},"moltis":{"name":"Moltis","model":{
                "id":"model","current":"left","choices":[{"id":"left","name":"North"}]}}},
            "chats":[],"hosts":[],"setup":ready(json!({}))
        })),
    );
    let composer = drawn(&ws, TALK);
    assert!(composer.contains("Lumen") && !composer.contains("Moltis"));
    ws.send(TALK, TALK, data(&json!({"open":"agent"})));
    let menu = drawn(&ws, TALK);
    assert!(menu.contains("Codex") && menu.contains("Lumen") && !menu.contains("Moltis"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_default_moltis_draft_does_not_switch_to_the_only_remaining_agent() {
    let (_dir, mut ws) = simple();
    ws.set_host("chat", data(&json!({
        "available":true,"default":"moltis","agents":["moltis"],"cwd":"/mods",
        "controls":{"moltis":{"name":"Lumen","model":{"id":"model","current":"left","choices":[{"id":"left","name":"North"}]}}},
        "chats":[],"hosts":[],"setup":ready(json!({}))
    })));
    ws.send(
        TALK,
        TALK,
        data(&json!({"msg":"draft","value":"My pending thought"})),
    );
    ws.take_outbox();
    publish(&mut ws, json!(["codex"]), ready(json!({})), json!([]));
    ws.send(TALK, TALK, "send-draft".into());
    let draft = drawn(&ws, TALK);
    assert!(draft.contains("My pending thought") && draft.contains("Your message is kept"));
    let card = format!("{TALK}/agent-setup#unavailable");
    assert!(drawn(&ws, &card).contains("Lumen is unavailable"));
    assert!(
        !heard(&mut ws)
            .iter()
            .any(|msg| msg.get("warm").is_some() || msg.get("start").is_some())
    );
    inventory(&mut ws, true);
    assert!(!heard(&mut ws).iter().any(|msg| msg.get("start").is_some()));
    ws.send(TALK, TALK, "send-draft".into());
    let start = heard(&mut ws)
        .into_iter()
        .find(|msg| msg.get("start").is_some())
        .unwrap();
    assert_eq!(start.get("start"), Some(&"moltis".into()));
    assert_eq!(
        start.get("settings").unwrap().get("model"),
        Some(&"left".into())
    );
}

#[test]
fn losing_the_models_capability_cancels_the_private_job_and_forgets_the_form() {
    let (_user, mut ws) = simple();
    open(&mut ws, false);
    press(&mut ws, PAGE, "Add provider");
    ws.send(PAGE, PAGE, data(&json!({"kind":"openai-codex"})));
    let login = request(
        press(&mut ws, PAGE, "Sign in with paste-back"),
        "oauth_manual",
    );
    respond(
        &mut ws,
        &login,
        json!({"event":"login","code":"","url":"https://example.invalid","expires_in":240}),
    );
    publish(&mut ws, json!(["codex"]), ready(json!({})), json!([]));
    assert!(ws.slot(PAGE).is_none());
    assert_eq!(
        request(heard(&mut ws), "cancel").get("ticket"),
        login.get("ticket")
    );
    inventory(&mut ws, true);
    let fresh = request(heard(&mut ws), "snapshot");
    assert_ne!(fresh.get("ticket"), login.get("ticket"));
    loaded(&mut ws, &fresh, true);
    respond(
        &mut ws,
        &login,
        json!({"event":"error","message":"Late sign-in error"}),
    );
    let page = drawn(&ws, PAGE);
    assert!(page.contains("Use by default") && !page.contains("Late sign-in error"));
}

#[test]
fn a_restored_session_keeps_its_draft_until_the_user_sends_again() {
    let (_dir, mut ws) = simple();
    inventory(&mut ws, true);
    ws.send(TALK, TALK, data(&json!({"pick_agent":"moltis"})));
    ws.send(TALK, TALK, data(&json!({"msg":"send","value":"Start"})));
    ws.send(
        "provider:chat",
        TALK,
        data(&json!({
            "reply":"agent-chat-start","ok":true,"chat":"c1","cwd":"/mods/window-1"
        })),
    );
    ws.take_outbox();
    let status = |ws: &mut Workspace, status: &str| {
        let chats = json!([{
            "id":"c1","owner":"shell","cwd":"/mods/window-1","agent":"moltis",
            "session":"saved","status":status,"view":{"status":"idle","rows":[]}
        }]);
        publish(ws, json!(["moltis"]), ready(json!({})), chats);
    };
    status(&mut ws, "reconnecting");
    ws.send(
        TALK,
        TALK,
        data(&json!({"msg":"send","value":"Continue here"})),
    );
    assert!(drawn(&ws, TALK).contains("when the chat is connected"));
    for phase in ["ended", "starting", "reconnecting"] {
        status(&mut ws, phase);
        ws.send(TALK, TALK, "send-draft".into());
        assert!(drawn(&ws, TALK).contains("Continue here"));
    }
    status(&mut ws, "live");
    assert!(!heard(&mut ws).iter().any(|msg| msg.get("prompt").is_some()));
    assert!(drawn(&ws, TALK).contains("Continue here"));
    ws.send(TALK, TALK, "send-draft".into());
    assert!(
        heard(&mut ws)
            .iter()
            .any(|msg| msg.get("prompt") == Some(&"Continue here".into()))
    );
}

#[test]
fn pick_moltis_keeps_the_prompt_until_setup_and_returns_to_the_same_draft() {
    let (_user, mut ws) = simple();
    open(&mut ws, false);
    assert!(ws.slot(CARD).is_none());
    ws.send(TALK, TALK, data(&json!({"pick_agent":"moltis"})));
    assert!(drawn(&ws, CARD).contains("Set up models"));
    ws.take_requests();
    press(&mut ws, CARD, "Set up models");
    assert!(format!("{:?}", ws.take_requests()).contains("settings-models"));
    ws.send(
        TALK,
        TALK,
        data(&json!({"msg":"send","value":"Hello from a draft"})),
    );
    assert!(!heard(&mut ws).iter().any(|msg| msg.get("start").is_some()));
    assert!(drawn(&ws, TALK).contains("Your message is kept"));
    inventory(&mut ws, true);
    assert!(ws.slot(CARD).is_none());
    assert!(drawn(&ws, TALK).contains("Hello from a draft"));
    ws.send(TALK, TALK, "send-draft".into());
    assert!(
        heard(&mut ws)
            .iter()
            .any(|msg| msg.get("start") == Some(&"moltis".into()))
    );
}

#[test]
fn save_custom_endpoint_in_private_message_and_confirm_a_billable_probe() {
    let (_user, mut ws) = simple();
    open(&mut ws, false);
    press(&mut ws, PAGE, "Add provider");
    field(&mut ws, "alias", "A");
    field(&mut ws, "endpoint", "http://localhost/v1");
    field(&mut ws, "key", "forgotten");
    field(&mut ws, "endpoint", "http://localhost:9000/v1");
    field(&mut ws, "manual", "first, second");
    let test = request(press(&mut ws, PAGE, "Test connection"), "test");
    assert!(test.get("draft").unwrap().get("key").is_none());
    loaded(&mut ws, &test, true);
    assert!(drawn(&ws, PAGE).contains("Found 2 model IDs"));
    field(&mut ws, "key", "fixture-secret");
    assert!(!format!("{:?}", ws.slot(PAGE).unwrap().state()).contains("fixture-secret"));
    let save = request(press(&mut ws, PAGE, "Save"), "save");
    assert_eq!(save.get("revision"), Some(&Data::Integer(7)));
    let draft = save.get("draft").unwrap();
    assert_eq!(draft.get("key"), Some(&"fixture-secret".into()));
    assert_eq!(
        draft.get("models"),
        Some(&data(&json!(["first", "second"])))
    );
    assert_eq!(
        draft.get("endpoint"),
        Some(&"http://localhost:9000/v1".into())
    );
    loaded(&mut ws, &save, true);
    assert!(press(&mut ws, PAGE, "Detect supported").is_empty());
    assert!(drawn(&ws, PAGE).contains("incur charges"));
    let detect = request(press(&mut ws, PAGE, "Run tests"), "detect");
    assert_eq!(detect.get("billable"), Some(&true.into()));
    respond(
        &mut ws,
        &detect,
        json!({"event":"progress","message":"Checked one model"}),
    );
    assert!(drawn(&ws, PAGE).contains("Checked one model"));
    let cancel = request(press(&mut ws, PAGE, "Cancel"), "cancel");
    assert_eq!(detect.get("ticket"), cancel.get("ticket"));
    loaded(&mut ws, &detect, false);
    let pick = request(press(&mut ws, PAGE, "Use by default"), "select");
    assert_eq!(pick.get("choice"), Some(&"right".into()));
}

#[test]
fn sign_in_challenge_lives_only_in_the_guarded_form() {
    let (_user, mut ws) = simple();
    open(&mut ws, false);
    ws.send("window-1", PAGE, "add".into());
    assert!(!drawn(&ws, PAGE).contains("Test connection"));
    press(&mut ws, PAGE, "Add provider");
    ws.send(PAGE, PAGE, data(&json!({"kind":"github-copilot"})));
    let oauth = request(press(&mut ws, PAGE, "Sign in"), "oauth");
    respond(
        &mut ws,
        &oauth,
        json!({"event":"login","code":"TEMP-CODE","url":"https://example.invalid/login","expires_in":240}),
    );
    let Some(Data::String(id)) = oauth.get("ticket") else {
        panic!()
    };
    let form = format!("{PAGE}/sign-in#{id}");
    assert!(drawn(&ws, &form).contains("TEMP-CODE"));
    for slot in [PAGE, &form] {
        assert!(!format!("{:?}", ws.slot(slot).unwrap().state()).contains("TEMP-CODE"));
    }
    let cancel = request(press(&mut ws, &form, "Cancel"), "cancel");
    assert_eq!(cancel.get("ticket"), oauth.get("ticket"));
    assert!(ws.slot(&form).is_none());
}

#[test]
fn the_hidden_page_does_no_work_and_leaving_cancels_its_request() {
    let (_user, mut ws) = simple();
    ws.set_window(crate::WindowState {
        id: Some(1),
        ..Default::default()
    });
    inventory(&mut ws, true);
    assert!(ws.slot(PAGE).is_none());
    assert!(heard(&mut ws).iter().all(|msg| msg.get("models").is_none()));
    ws.set_mod_window("settings-models", Some(crate::WindowState::default()));
    let request_id = request(heard(&mut ws), "snapshot");
    ws.set_mod_window("settings-models", None);
    assert!(ws.slot(PAGE).is_none());
    let cancel = request(heard(&mut ws), "cancel");
    assert_eq!(cancel.get("ticket"), request_id.get("ticket"));
}

#[test]
fn edit_preserves_manual_ids_and_the_saved_credential_on_the_same_endpoint() {
    let (_user, mut ws) = simple();
    open(&mut ws, true);
    press(&mut ws, PAGE, "Edit");
    field(&mut ws, "alias", "New name");
    let save = request(press(&mut ws, PAGE, "Save"), "save");
    let draft = save.get("draft").unwrap();
    assert_eq!(draft.get("models"), Some(&data(&json!(["same"]))));
    assert_eq!(draft.get("id"), Some(&"p".into()));
    assert!(draft.get("key").is_none());
    respond(
        &mut ws,
        &save,
        json!({"event":"error","code":"stale","message":"Reload and try again."}),
    );
    assert!(drawn(&ws, PAGE).contains("Reload and try again."));
    assert!(drawn(&ws, PAGE).contains("New name"));
    press(&mut ws, PAGE, "Back");
    assert!(drawn(&ws, PAGE).contains("Use by default"));
}

#[test]
fn individual_models_and_destructive_account_actions_are_scoped() {
    let (_user, mut ws) = simple();
    open(&mut ws, true);
    press(&mut ws, PAGE, "More");
    let favorite = request(press(&mut ws, PAGE, "Favorite"), "model");
    assert_eq!(favorite.get("choice"), Some(&"left".into()));
    assert_eq!(favorite.get("favorite"), Some(&true.into()));
    assert_eq!(favorite.get("enabled"), Some(&true.into()));
    loaded(&mut ws, &favorite, true);
    assert!(press(&mut ws, PAGE, "Test model").is_empty());
    let test = request(press(&mut ws, PAGE, "Run tests"), "detect");
    assert_eq!(test.get("model"), Some(&"same".into()));
    assert_eq!(test.get("id"), Some(&"p".into()));
    loaded(&mut ws, &test, true);
    assert!(press(&mut ws, PAGE, "Remove").is_empty());
    assert!(press(&mut ws, PAGE, "Cancel").is_empty());
    assert!(press(&mut ws, PAGE, "Sign out").is_empty());
    let sign_out = request(press(&mut ws, PAGE, "Sign out"), "sign_out");
    assert_eq!(sign_out.get("id"), Some(&"p".into()));
}

#[test]
fn codex_paste_back_is_private_one_shot_and_automatic_login_remains_available() {
    let (_user, mut ws) = simple();
    open(&mut ws, false);
    press(&mut ws, PAGE, "Add provider");
    ws.send(PAGE, PAGE, data(&json!({"kind":"openai-codex"})));
    let manual = request(
        press(&mut ws, PAGE, "Sign in with paste-back"),
        "oauth_manual",
    );
    let ticket = manual.get("ticket").unwrap();
    let Data::String(id) = ticket else {
        panic!()
    };
    let form = format!("{PAGE}/sign-in#{id}");
    respond(
        &mut ws,
        &manual,
        json!({"event":"login","code":"","url":"https://example.invalid/session","expires_in":240}),
    );
    let prompt = drawn(&ws, &form);
    assert!(prompt.contains("full callback URL") && prompt.contains("Callback URL"));
    assert!(!prompt.contains("If the page gives you a code"));
    let callback = "http://localhost/callback?code=fixture";
    ws.send(
        &form,
        &form,
        data(&json!({"field":"code","value":callback,"secret":true})),
    );
    for slot in [PAGE, &form] {
        let state = format!("{:?}", ws.slot(slot).unwrap().state());
        assert!(!state.contains("fixture") && !state.contains("example.invalid"));
        assert!(!drawn(&ws, slot).contains(callback));
        let snapshot = format!(
            "{:?}",
            ws.slot(slot).unwrap().view().unwrap().snapshot().tree
        );
        assert!(!snapshot.contains("fixture") && !snapshot.contains("example.invalid"));
    }
    let submitted = request(press(&mut ws, &form, "Continue"), "callback");
    assert_eq!(submitted.get("ticket"), Some(ticket));
    assert_eq!(submitted.get("input"), Some(&callback.into()));
    assert!(ws.slot(&form).is_none());
    ws.send(
        PAGE,
        PAGE,
        data(&json!({"account":id.to_string(),"code":callback})),
    );
    assert!(heard(&mut ws).is_empty());
    respond(
        &mut ws,
        &manual,
        json!({"event":"error","message":"Update the helper."}),
    );
    let automatic = request(press(&mut ws, PAGE, "Sign in"), "oauth");
    assert_ne!(automatic.get("ticket"), Some(ticket));
    assert!(!format!("{automatic:?}").contains("fixture"));
    respond(
        &mut ws,
        &automatic,
        json!({
            "event":"login","code":"","url":"https://example.invalid/next","expires_in":240
        }),
    );
    // A delayed action on the rejected form must not cancel its replacement.
    ws.send(
        PAGE,
        PAGE,
        data(&json!({"cancel":true,"account":id.to_string()})),
    );
    assert!(heard(&mut ws).is_empty());
    let Some(Data::String(current)) = automatic.get("ticket") else {
        panic!()
    };
    let form = format!("{PAGE}/sign-in#{current}");
    assert!(!drawn(&ws, &form).contains("Callback URL"));
    let cancel = request(press(&mut ws, &form, "Cancel"), "cancel");
    assert_eq!(cancel.get("ticket"), automatic.get("ticket"));
    assert!(drawn(&ws, PAGE).contains("Sign-in cancelled."));
}

#[test]
fn tuning_uses_the_endpoint_scoped_choice_and_preserves_false() {
    let (_user, mut ws) = simple();
    open(&mut ws, true);
    press(&mut ws, PAGE, "More");
    press(&mut ws, PAGE, "Advanced");
    assert!(drawn(&ws, PAGE).contains("Protocol"));
    assert!(!drawn(&ws, PAGE).contains("Streaming transport"));
    assert!(!drawn(&ws, PAGE).contains("Fallback models"));
    field(&mut ws, "context", "0");
    assert!(press(&mut ws, PAGE, "Apply settings").is_empty());
    assert!(drawn(&ws, PAGE).contains("whole number"));
    field(&mut ws, "context", "8192");
    for (setting, value) in [
        ("wire_api", "responses"),
        ("strict_tools", "off"),
        ("tool_mode", "text"),
        ("cache_retention", "short"),
    ] {
        ws.send(PAGE, PAGE, data(&json!({"toggle":setting})));
        ws.send(PAGE, PAGE, data(&json!({"pick":value})));
    }
    let edit = request(press(&mut ws, PAGE, "Apply settings"), "tune");
    assert_eq!(edit.get("choice"), Some(&"left".into()));
    assert_eq!(
        edit.get("tuning"),
        Some(&data(
            &json!({"context_window":8192,"strict_tools":false,"wire_api":"responses","tool_mode":"text","cache_retention":"short"})
        ))
    );
}

fn routing(ws: &mut Workspace, existing: Value) {
    inventory(ws, true);
    let ticket = request(heard(ws), "snapshot");
    respond(
        ws,
        &ticket,
        json!({"event":"result","snapshot":{
            "revision":19,"supports_routing":true,"catalog":[],"default_choice":"main",
            "providers":[
                {"id":"here","kind":"custom","alias":"Local","endpoint":"http://localhost:7777/v1",
                "enabled":true,"ready":true,"models":[
                    {"id":"work","choice":"main","enabled":true,"status":"supported","tuning":existing},
                    {"id":"backup","choice":"local-b","enabled":true,"status":"untested"},
                    {"id":"limited","choice":"limited","enabled":true,"status":"limited"}]},
                {"id":"there","kind":"custom","alias":"Hosted","endpoint":"https://example.invalid/v1",
                "enabled":true,"ready":true,"models":[
                    {"id":"backup","choice":"remote-b","enabled":true,"status":"supported"},
                    {"id":"hidden","choice":"disabled","enabled":false,"status":"supported"}]}
            ]
        }}),
    );
    press(ws, PAGE, "More");
    press(ws, PAGE, "Advanced");
    assert!(drawn(ws, PAGE).contains("Streaming transport"));
}

fn choose_advanced(ws: &mut Workspace, setting: &str, choice: &str) {
    ws.send(PAGE, PAGE, data(&json!({"toggle":setting})));
    ws.send(PAGE, PAGE, data(&json!({"pick":choice})));
}

#[test]
fn review_pins_order_and_discloses_each_destination_before_enabling() {
    let (_user, mut ws) = simple();
    routing(&mut ws, json!({"tool_mode":"off","context_window":4096}));
    for choice in [
        "main", "limited", "disabled", "missing", "local-b", "local-b", "remote-b",
    ] {
        ws.send(PAGE, PAGE, data(&json!({"route":choice})));
    }
    ws.send(PAGE, PAGE, data(&json!({"move":"remote-b","earlier":true})));
    assert!(press(&mut ws, PAGE, "Review fallbacks").is_empty());
    let review = drawn(&ws, PAGE);
    for visible in [
        "conversation",
        "tool data",
        "http://localhost:7777/v1",
        "https://example.invalid/v1",
        "1. Hosted · backup",
        "2. Local · backup",
    ] {
        assert!(review.contains(visible), "missing {visible}");
    }
    assert!(press(&mut ws, PAGE, "Back").is_empty());
    choose_advanced(&mut ws, "stream_transport", "sse");
    assert!(press(&mut ws, PAGE, "Review fallbacks").is_empty());
    // The list being confirmed cannot change under the review screen.
    ws.send(PAGE, PAGE, data(&json!({"drop":"remote-b"})));
    let save = request(press(&mut ws, PAGE, "Allow these fallbacks"), "tune");
    assert_eq!(save.get("revision"), Some(&Data::Integer(19)));
    assert_eq!(save.get("confirmed"), Some(&true.into()));
    assert_eq!(save.get("choice"), Some(&"main".into()));
    assert_eq!(
        save.get("tuning"),
        Some(&data(
            &json!({"fallbacks":["remote-b","local-b"],"stream_transport":"sse","tool_mode":"off","context_window":4096})
        ))
    );
    respond(
        &mut ws,
        &save,
        json!({"event":"error","code":"stale","message":"Reload settings."}),
    );
    assert!(drawn(&ws, PAGE).contains("Reload settings."));
    assert!(heard(&mut ws).is_empty());
    assert!(press(&mut ws, PAGE, "Review fallbacks").is_empty());
}

#[test]
fn websocket_requires_custom_responses_and_disabled_fallbacks_are_omitted() {
    let (_user, mut ws) = simple();
    routing(
        &mut ws,
        json!({"fallbacks":["remote-b"],"tool_mode":"native"}),
    );
    choose_advanced(&mut ws, "stream_transport", "websocket");
    assert!(drawn(&ws, PAGE).contains("WebSocket requires"));
    press(&mut ws, PAGE, "Remove");
    choose_advanced(&mut ws, "wire_api", "responses");
    choose_advanced(&mut ws, "stream_transport", "websocket");
    let save = request(press(&mut ws, PAGE, "Apply settings"), "tune");
    assert_eq!(
        save.get("tuning"),
        Some(&data(
            &json!({"wire_api":"responses","stream_transport":"websocket","tool_mode":"native"})
        ))
    );
}

#[test]
fn changing_protocol_drops_websocket_and_an_unknown_choice_cannot_be_replaced_by_name() {
    let (_user, mut ws) = simple();
    routing(
        &mut ws,
        json!({"wire_api":"responses","stream_transport":"auto","fallbacks":["expired-grant"]}),
    );
    assert!(drawn(&ws, PAGE).contains("Unavailable destination"));
    assert!(press(&mut ws, PAGE, "Review fallbacks").is_empty());
    assert!(drawn(&ws, PAGE).contains("A destination is unavailable"));
    press(&mut ws, PAGE, "Remove");
    choose_advanced(&mut ws, "wire_api", "chat-completions");
    let save = request(press(&mut ws, PAGE, "Apply settings"), "tune");
    assert_eq!(
        save.get("tuning"),
        Some(&data(&json!({"wire_api":"chat-completions"})))
    );
}

const LOCAL: &str = "settings-models/simple-models#page/simple-local-models#local";

fn local_snapshot(state: &str) -> Value {
    json!({"event":"result","snapshot":{"supports_local":true,"supports_routing":true,
        "catalog":[],"revision":21,"default_choice":"cloud",
        "providers":[
            {"id":"cloud","kind":"custom","alias":"Cloud","endpoint":"https://test.invalid","ready":true,"enabled":true,"models":[{"id":"cloud","choice":"cloud","status":"supported","enabled":true}]},
            {"id":"on-device","kind":"local-llm","alias":"Local alias","endpoint":"local://gguf","ready":true,"enabled":true,"models":[{"id":"custom-gguf-Zml4dHVyZS9kZW1v.dGlueS5nZ3Vm","choice":"device-grant","status":"untested","enabled":true}]}
        ],
        "local":{"total_ram_gb":24,"backends":["GGUF","MLX"],
            "suggestions":[{"backend":"GGUF","name":"Suggested model","id":"example-small"}],
            "results":[],
            "models":[{"id":"custom-gguf-Zml4dHVyZS9kZW1v.dGlueS5nZ3Vm","name":"Offline model","backend":"GGUF","state":state,"bytes":2147483648_i64,"gpu_layers":5,"idle_timeout_secs":120}]
        }
    }})
}

fn local_open(ws: &mut Workspace) {
    inventory(ws, true);
    let ticket = request(heard(ws), "snapshot");
    let mut initial = local_snapshot("unloaded");
    initial["snapshot"]["local"] = Value::Null;
    respond(ws, &ticket, initial);
    assert!(!drawn(ws, PAGE).contains("Local alias"));
    assert!(heard(ws).is_empty());
    let status = request(press(ws, PAGE, "Local models"), "local");
    assert_eq!(status.get("action"), Some(&data(&json!({"kind":"status"}))));
    respond(ws, &status, local_snapshot("unloaded"));
    assert!(drawn(ws, LOCAL).contains("24 GB RAM"));
    assert!(heard(ws).is_empty());
}

fn local_field(ws: &mut Workspace, key: &str, value: &str) {
    ws.send(LOCAL, LOCAL, data(&json!({"field":key,"value":value})));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn local_is_opt_in_and_never_an_http_provider_or_fallback() {
    let (_user, mut ws) = simple();
    open(&mut ws, true);
    assert!(!drawn(&ws, PAGE).contains("Local models"));
    ws.send(PAGE, PAGE, "local-models".into());
    assert!(heard(&mut ws).is_empty());
    assert!(ws.slot(LOCAL).is_none());
    let (_other, mut ws) = simple();
    local_open(&mut ws);
    press(&mut ws, LOCAL, "Back");
    assert!(ws.slot(LOCAL).is_none());
    press(&mut ws, PAGE, "More");
    press(&mut ws, PAGE, "Advanced");
    assert!(drawn(&ws, PAGE).contains("No other enabled models available"));
}

#[test]
fn local_search_and_download_need_separate_consent_then_cancellation_refreshes() {
    let (_user, mut ws) = simple();
    local_open(&mut ws);
    local_field(&mut ws, "query", "small");
    assert!(press(&mut ws, LOCAL, "Search").is_empty());
    assert!(drawn(&ws, LOCAL).contains("Hugging Face"));
    let search = request(press(&mut ws, LOCAL, "Send search"), "local");
    assert_eq!(
        search.get("action"),
        Some(&data(
            &json!({"kind":"search","query":"small","backend":"GGUF","consent":true})
        ))
    );
    let mut results = local_snapshot("unloaded");
    results["snapshot"]["local"]["results"] =
        json!([{"id":"fixture/repo","downloads":20,"likes":10}]);
    respond(&mut ws, &search, results);
    assert!(press(&mut ws, LOCAL, "Review").is_empty());
    assert!(drawn(&ws, LOCAL).contains("disk space"));
    assert!(press(&mut ws, LOCAL, "Download model").is_empty());
    assert!(drawn(&ws, LOCAL).contains("exact .gguf"));
    local_field(&mut ws, "file", "fixture.gguf");
    let download = request(press(&mut ws, LOCAL, "Download model"), "local");
    assert_eq!(
        download.get("action"),
        Some(&data(
            &json!({"kind":"download","id":"fixture/repo","backend":"GGUF","filename":"fixture.gguf","consent":true})
        ))
    );
    respond(
        &mut ws,
        &download,
        json!({"event":"progress","message":"Downloading model… 33%"}),
    );
    assert!(drawn(&ws, LOCAL).contains("33%"));
    let sent = press(&mut ws, LOCAL, "Cancel");
    let cancel = request(sent.clone(), "cancel");
    assert_eq!(cancel.get("ticket"), download.get("ticket"));
    let refresh = request(sent, "local");
    assert_eq!(
        refresh.get("action"),
        Some(&data(&json!({"kind":"status"})))
    );
    respond(&mut ws, &download, local_snapshot("active"));
    respond(&mut ws, &refresh, local_snapshot("unloaded"));
    assert!(drawn(&ws, LOCAL).contains("unloaded"));
    assert!(press(&mut ws, LOCAL, "Download").is_empty());
    assert!(drawn(&ws, LOCAL).contains("example-small"));
    assert!(press(&mut ws, LOCAL, "Cancel").is_empty());
}

#[test]
fn local_management_settings_selection_and_confirmed_removal_use_the_right_ids() {
    let (_user, mut ws) = simple();
    local_open(&mut ws);
    for (label, kind, next) in [("Load", "load", "active"), ("Unload", "unload", "unloaded")] {
        let msg = request(press(&mut ws, LOCAL, label), "local");
        assert_eq!(
            msg.get("action"),
            Some(&data(
                &json!({"kind":kind,"id":"custom-gguf-Zml4dHVyZS9kZW1v.dGlueS5nZ3Vm"})
            ))
        );
        respond(&mut ws, &msg, local_snapshot(next));
    }
    press(&mut ws, LOCAL, "Settings");
    local_field(&mut ws, "layers", "-1");
    assert!(press(&mut ws, LOCAL, "Save settings").is_empty());
    local_field(&mut ws, "layers", "12");
    local_field(&mut ws, "idle", "0");
    let settings = request(press(&mut ws, LOCAL, "Save settings"), "local");
    assert_eq!(
        settings.get("action"),
        Some(&data(
            &json!({"kind":"settings","id":"custom-gguf-Zml4dHVyZS9kZW1v.dGlueS5nZ3Vm","gpu_layers":12,"idle_timeout_secs":0})
        ))
    );
    respond(&mut ws, &settings, local_snapshot("idle"));
    let select = request(press(&mut ws, LOCAL, "Use by default"), "select");
    assert_eq!(select.get("choice"), Some(&"device-grant".into()));
    let mut result = local_snapshot("idle");
    result["snapshot"]["local"] = Value::Null;
    result["snapshot"]["default_choice"] = json!("device-grant");
    respond(&mut ws, &select, result);
    assert!(drawn(&ws, LOCAL).contains("Default"));
    assert!(press(&mut ws, LOCAL, "Remove").is_empty());
    assert!(drawn(&ws, LOCAL).contains("Cached weights stay on disk"));
    let remove = request(press(&mut ws, LOCAL, "Remove model"), "local");
    assert_eq!(
        remove.get("action"),
        Some(&data(
            &json!({"kind":"remove","id":"custom-gguf-Zml4dHVyZS9kZW1v.dGlueS5nZ3Vm","consent":true})
        ))
    );
}

#[test]
fn missing_weights_can_be_removed_but_never_loaded_or_selected() {
    let (_user, mut ws) = simple();
    local_open(&mut ws);
    let refresh = request(press(&mut ws, LOCAL, "Refresh"), "local");
    respond(&mut ws, &refresh, local_snapshot("missing"));
    assert!(drawn(&ws, LOCAL).contains("Weights are missing"));
    for kind in ["load", "select"] {
        ws.send(
            LOCAL,
            LOCAL,
            data(&json!({"kind":kind,"id":"custom-gguf-Zml4dHVyZS9kZW1v.dGlueS5nZ3Vm"})),
        );
        assert!(heard(&mut ws).is_empty());
    }
    assert!(press(&mut ws, LOCAL, "Remove").is_empty());
    assert!(drawn(&ws, LOCAL).contains("Remove model"));
}

#[test]
fn changed_default_does_not_move_a_draft_and_failed_starts_restore_the_prompt() {
    let (_dir, mut ws) = simple();
    inventory(&mut ws, true);
    ws.send(TALK, TALK, data(&json!({"pick_agent":"moltis"})));
    ws.send(
        TALK,
        TALK,
        data(&json!({"msg":"draft","value":"Keep this draft"})),
    );
    ws.set_host("chat",data(&json!({
        "available":true,"agents":["codex","moltis"],"default":"codex","setup":ready(json!({})),
        "controls":{"moltis":{"name":"Lumen","model":{
            "current":"right","current_name":"B · same","id":"model","send":"setting","kind":"select",
            "choices":[{"id":"right","name":"B · same","description":"http://localhost:9002/v1"}]}}},
        "chats":[],"hosts":[]
    })));
    let before = drawn(&ws, TALK);
    assert!(before.contains("Keep this draft"));
    assert!(before.contains("Model unavailable"));
    ws.take_outbox();
    ws.send(TALK, TALK, "send-draft".into());
    let start = |ws: &mut Workspace| {
        heard(ws)
            .into_iter()
            .find(|msg| msg.get("start") == Some(&"moltis".into()))
            .unwrap()
    };
    let settings = start(&mut ws);
    assert_eq!(
        settings.get("settings").unwrap().get("model"),
        Some(&"left".into())
    );
    assert!(settings.get("draft_model").is_none());
    ws.send("provider:chat",TALK,data(&json!({"reply":"agent-chat-start","ok":false,"error":"That model is no longer available."})));
    assert!(drawn(&ws, TALK).contains("Keep this draft"));
    ws.send(TALK, TALK, data(&json!({"pick:setting:model":"right"})));
    let view = drawn(&ws, TALK);
    assert!(view.contains("B · same") && !view.contains("no longer available"));
    ws.send(TALK, TALK, "send-draft".into());
    assert_eq!(
        start(&mut ws).get("settings").unwrap().get("model"),
        Some(&"right".into())
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn draft_destination(changes: &[Value], after_switch: Option<Value>) -> Data {
    let (_dir, mut ws) = simple();
    inventory(&mut ws, true);
    ws.send(TALK, TALK, data(&json!({"pick_agent":"moltis"})));
    for change in changes {
        ws.send(TALK, TALK, data(change));
    }

    // Both endpoints still offer the same model name. Only the default changes.
    inventory_with_default(&mut ws, Some(("right", "B · same")));
    if let Some(change) = after_switch {
        ws.send(TALK, TALK, data(&change));
    }
    ws.take_outbox();
    ws.send(TALK, TALK, "send-draft".into());
    let start = heard(&mut ws)
        .into_iter()
        .find(|msg| msg.get("start") == Some(&"moltis".into()))
        .expect("start Lumen with the prepared draft");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    start.get("settings").unwrap().get("model").unwrap().clone()
}

#[test]
fn draft_destination_is_bound_when_a_file_is_picked_without_typing() {
    let file = json!({"drop":true,"paths":["/tmp/notes.txt"]});
    assert_eq!(draft_destination(&[file], None), "left".into());
}

#[test]
fn draft_destination_is_bound_when_a_suggestion_fills_the_composer() {
    let suggestion = json!({"suggested":{"text":"Explain this","by":"Example","n":1}});
    assert_eq!(draft_destination(&[suggestion], None), "left".into());
}

#[test]
fn draft_destination_after_removing_the_last_file_keeps_only_explicit_picks() {
    let file = json!({"drop":true,"paths":["/tmp/notes.txt"]});
    let remove = json!({"unfile":1});
    let next = json!({"drop":true,"paths":["/tmp/next.txt"]});
    let cleared = [file.clone(), remove.clone()];
    assert_eq!(
        draft_destination(&cleared, Some(next.clone())),
        "right".into()
    );
    let picked = [json!({"pick:setting:model":"left"}), file, remove];
    assert_eq!(draft_destination(&picked, Some(next)), "left".into());
}

#[test]
fn a_failed_search_cannot_relabel_a_previous_backends_downloads() {
    let (_dir, mut ws) = simple();
    local_open(&mut ws);
    local_field(&mut ws, "query", "demo");
    for backend in ["GGUF", "MLX"] {
        ws.send(LOCAL, LOCAL, data(&json!({"backend":backend})));
        press(&mut ws, LOCAL, "Search");
        let search = request(press(&mut ws, LOCAL, "Send search"), "local");
        assert_eq!(
            search.get("action").unwrap().get("backend"),
            Some(&backend.into())
        );
        if backend == "GGUF" {
            let mut results = local_snapshot("unloaded");
            results["snapshot"]["local"]["results"] =
                json!([{"id":"fixture/gguf","downloads":2,"likes":1}]);
            respond(&mut ws, &search, results);
            assert!(drawn(&ws, LOCAL).contains("fixture/gguf"));
            continue;
        }
        respond(
            &mut ws,
            &search,
            json!({"event":"error","message":"Offline"}),
        );
        assert!(!drawn(&ws, LOCAL).contains("fixture/gguf"));
        ws.send(LOCAL, LOCAL, data(&json!({"result":1})));
        assert!(!drawn(&ws, LOCAL).contains("Download model"));
        press(&mut ws, LOCAL, "Search");
        let late = request(press(&mut ws, LOCAL, "Send search"), "local");
        let refresh = request(press(&mut ws, LOCAL, "Cancel"), "local");
        let mut stale = local_snapshot("unloaded");
        stale["snapshot"]["local"]["results"] =
            json!([{"id":"fixture/late","downloads":2,"likes":1}]);
        respond(&mut ws, &late, stale);
        respond(&mut ws, &refresh, local_snapshot("unloaded"));
        assert!(!drawn(&ws, LOCAL).contains("fixture/late"));
    }
}
