use super::*;

const COMPUTERS: &str = "settings-models/simple-models#page/simple-model-accounts#computers";
const ACCOUNTS: &str = "settings-models/simple-models#page/simple-model-accounts#accounts";

fn settings(ws: &mut Workspace, ticket: &Data, remote: bool) {
    respond(
        ws,
        ticket,
        json!({"event":"result","hosts":[{"id":"lab","label":"Lab","target":"demo@box"}],
        "snapshot":{"profile":"simple","revision":if remote {23} else {7},
        "catalog":[
            {"kind":"custom","name":"Custom","endpoint":"","auth":"optional_key","available":true},
            {"kind":"openai-codex","name":"Codex","endpoint":"https://example.invalid/api","auth":"oauth","available":true}],
        "providers":[{"id":"p","alias":if remote {"Hosted"} else {"Here"},"kind":"custom","endpoint":"https://example.invalid/v1","ready":true,"enabled":true,
            "models":[{"id":"offline","enabled":false,"status":"supported","choice":"blocked"},
                {"id":"vision.2","enabled":true,"status":"supported","choice":"opaque"}]}],
        "imports":[{"kind":"openai-codex","label":"Codex CLI (~/.codex/auth.json)","source":"codex-cli","audience":"https://example.invalid/api"}],
        "auxiliary":{"titles":"opaque"}}}),
    );
}

fn start(ws: &mut Workspace) {
    inventory(ws, true);
    let ticket = request(heard(ws), "snapshot");
    settings(ws, &ticket, false);
}

#[test]
fn legacy_snapshot_has_no_account_or_host_controls() {
    let (_user, mut ws) = simple();
    open(&mut ws, true);
    let page = drawn(&ws, PAGE);
    for label in ["Import account", "Auxiliary models", "Switch computer"] {
        assert!(!page.contains(label));
    }
}

#[test]
fn only_reviewed_source_and_audience_can_be_imported() {
    let (_user, mut ws) = simple();
    start(&mut ws);
    assert!(press(&mut ws, PAGE, "Import account").is_empty());
    assert!(press(&mut ws, ACCOUNTS, "Review").is_empty());
    let review = drawn(&ws, ACCOUNTS);
    for label in [
        "~/.codex/auth.json",
        "https://example.invalid/api",
        "Simple profile",
        "rotate",
    ] {
        assert!(review.contains(label), "{label}");
    }
    assert!(press(&mut ws, ACCOUNTS, "Back").is_empty());
    press(&mut ws, ACCOUNTS, "Review");
    ws.send(
        ACCOUNTS,
        ACCOUNTS,
        data(&json!({"field":"alias","value":"Development"})),
    );
    let import = request(press(&mut ws, ACCOUNTS, "Import and check"), "import");
    for (key, value) in [
        ("source", "codex-cli"),
        ("alias", "Development"),
        ("audience", "https://example.invalid/api"),
        ("kind", "openai-codex"),
    ] {
        assert_eq!(import.get(key), Some(&value.into()));
    }
    assert_eq!(import.get("consent"), Some(&true.into()));
    assert_eq!(import.get("revision"), Some(&Data::Integer(7)));
    assert!(import.get("draft").is_none());
    assert!(import.get("remote").is_none());
}

#[test]
fn auxiliary_review_uses_the_actual_endpoint_and_choice_and_supports_clear() {
    let (_user, mut ws) = simple();
    start(&mut ws);
    press(&mut ws, PAGE, "Auxiliary models");
    let roles = drawn(&ws, ACCOUNTS);
    assert!(roles.contains("Image analysis") && roles.contains("Chat titles"));
    assert!(press(&mut ws, ACCOUNTS, "Choose").is_empty());
    assert!(!drawn(&ws, ACCOUNTS).contains("offline"));
    assert!(press(&mut ws, ACCOUNTS, "Review").is_empty());
    let review = drawn(&ws, ACCOUNTS);
    for expected in [
        "Here · vision.2",
        "https://example.invalid/v1",
        "older messages, tool inputs and results",
        "Simple profile",
    ] {
        assert!(review.contains(expected), "{expected}");
    }
    let update = request(press(&mut ws, ACCOUNTS, "Save preference"), "auxiliary");
    assert_eq!(update.get("role"), Some(&"compaction".into()));
    assert_eq!(update.get("choice"), Some(&"opaque".into()));
    assert_eq!(update.get("consent"), Some(&true.into()));
    settings(&mut ws, &update, false);
    let clear = request(press(&mut ws, ACCOUNTS, "Clear"), "auxiliary");
    assert_eq!(clear.get("role"), Some(&"titles".into()));
    assert!(clear.get("choice").is_none());
    assert_eq!(clear.get("consent"), Some(&false.into()));
}

fn approve_computer(ws: &mut Workspace) -> Data {
    assert!(press(ws, PAGE, "Switch computer").is_empty());
    assert!(press(ws, COMPUTERS, "Review").is_empty());
    let review = drawn(ws, COMPUTERS);
    for label in ["demo@box", "SSH", "Simple profile", "keys"] {
        assert!(review.contains(label), "{label}");
    }
    let remote = request(press(ws, COMPUTERS, "Manage this computer"), "snapshot");
    assert_eq!(remote.get("authorize"), Some(&true.into()));
    let binding = remote.get("remote").unwrap();
    assert_eq!(binding.get("target"), Some(&"demo@box".into()));
    assert_eq!(binding.get("token"), remote.get("ticket"));
    settings(ws, &remote, true);
    let page = drawn(ws, PAGE);
    assert!(page.contains("Hosted") && page.contains("demo@box"));
    assert!(!page.contains("Import account"));
    remote
}

#[test]
fn switching_drops_keys_login_and_ignores_the_previous_computers_events() {
    let (_user, mut ws) = simple();
    start(&mut ws);
    press(&mut ws, PAGE, "Add provider");
    field(&mut ws, "endpoint", "http://localhost/v1");
    field(&mut ws, "key", "fixture-local");
    let remote = approve_computer(&mut ws);
    press(&mut ws, PAGE, "Add provider");
    field(&mut ws, "endpoint", "http://localhost/v1");
    let test = request(press(&mut ws, PAGE, "Test connection"), "test");
    assert_eq!(test.get("remote"), remote.get("remote"));
    assert!(test.get("draft").unwrap().get("key").is_none());
    press(&mut ws, PAGE, "Cancel");
    ws.send(PAGE, PAGE, data(&json!({"kind":"openai-codex"})));
    let page = drawn(&ws, PAGE);
    assert!(!page.contains("label: \"Sign in\""));
    let manual = request(
        press(&mut ws, PAGE, "Sign in with paste-back"),
        "oauth_manual",
    );
    assert_eq!(manual.get("remote"), remote.get("remote"));
    assert_eq!(manual.get("revision"), Some(&Data::Integer(23)));
    respond(
        &mut ws,
        &manual,
        json!({"event":"login","url":"https://example.invalid/token","code":"","expires_in":30}),
    );
    assert!(drawn(&ws, PAGE).contains("demo@box"));
    let switched = press(&mut ws, PAGE, "This computer");
    let close = request(switched.clone(), "close");
    assert_eq!(close.get("remote"), remote.get("remote"));
    let here = request(switched, "snapshot");
    assert!(here.get("remote").is_none());
    settings(&mut ws, &here, false);
    settings(&mut ws, &manual, true);
    let page = drawn(&ws, PAGE);
    assert!(page.contains("Here") && !page.contains("Hosted"));
    ws.send(PAGE,PAGE,data(&json!({"account":manual.get("ticket").unwrap().as_str().unwrap(),"code":"fake-callback"})));
    assert!(heard(&mut ws).is_empty());
}

#[test]
fn scope_error_expires_approval_instead_of_retrying_the_remote_action_locally() {
    let (_user, mut ws) = simple();
    start(&mut ws);
    approve_computer(&mut ws);
    press(&mut ws, PAGE, "Add provider");
    field(&mut ws, "endpoint", "https://example.invalid");
    field(&mut ws, "key", "remote-only");
    let test = request(press(&mut ws, PAGE, "Test connection"), "test");
    respond(
        &mut ws,
        &test,
        json!({"event":"error","code":"scope","message":"Host key changed"}),
    );
    let page = drawn(&ws, PAGE);
    assert!(page.contains("Host key changed") && !page.contains("Test connection"));
    let sent = heard(&mut ws);
    assert!(sent.iter().all(|msg| {
        msg.get("models")
            .is_none_or(|value| value.get("op") == Some(&"close".into()))
    }));
}

#[test]
fn image_and_title_reviews_show_what_the_model_will_receive_before_saving() {
    for (index, scope) in [
        (1, "the images in your prompt"),
        (2, "up to 1,000 characters from the first assistant reply"),
    ] {
        let (_user, mut ws) = simple();
        start(&mut ws);
        press(&mut ws, PAGE, "Auxiliary models");
        let mut choices = Vec::new();
        presses(
            ws.slot(ACCOUNTS).unwrap().view().unwrap(),
            "Choose",
            &mut choices,
        );
        ws.dispatch(ACCOUNTS, &choices[index]);
        assert!(heard(&mut ws).is_empty());
        assert!(press(&mut ws, ACCOUNTS, "Review").is_empty());
        let review = drawn(&ws, ACCOUNTS);
        assert!(review.contains(scope) && review.contains("will ask before sending"));
        assert!(press(&mut ws, ACCOUNTS, "Back").is_empty());
    }
}

#[test]
fn opening_the_host_picker_discards_an_unfinished_destination_review() {
    let (_user, mut ws) = simple();
    start(&mut ws);
    press(&mut ws, PAGE, "Auxiliary models");
    press(&mut ws, ACCOUNTS, "Choose");
    press(&mut ws, ACCOUNTS, "Review");
    assert!(drawn(&ws, ACCOUNTS).contains("Save preference"));
    assert!(press(&mut ws, PAGE, "Switch computer").is_empty());
    assert!(ws.slot(ACCOUNTS).is_none());
    assert!(drawn(&ws, COMPUTERS).contains("Saved SSH computers"));
    press(&mut ws, COMPUTERS, "Back");
    assert!(drawn(&ws, PAGE).contains("Add provider"));
}
