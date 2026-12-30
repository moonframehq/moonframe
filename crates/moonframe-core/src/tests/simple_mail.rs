//! A generated Simple window, backed by local props or the real account-mail
//! component. Intercept requests at the provider boundary, before any network.
use {
    super::*,
    crate::{Acting, Input, ListWindow, ViewAct, ViewTree},
    serde_json::{Value, json},
};

const WINDOW: &str = "window-1";
const MAIL: &str = "window-1/mail-workspace#desk";
const LIVE: &str = "window-1/mail-workspace#desk/account-mail#connected";

const LOCAL: &str = r#"
local home = { id = "home", name = "Personal", email = "me@example.org", threads = {
    { id = "a", sender = "Alex", time = "Monday", subject = "New poster", unread = true, messages = {
        { from = "Rae", email = "rae@example.org", body = "Use [indigo]", attachments = {
            { name = "proof.pdf", size = 12400, type = "application/pdf" },
        } },
        { from = "Alex", email = "alex@example.org", to = "me@example.org", body = "Ready to print?" },
    } },
    { id = "b", from = "Jo", subject = "Dinner", body = "Meet at seven", starred = true },
    { id = "c", from = "Alex", email = "alex@example.org", folder = "Orders", subject = "Stationery", body = "New letterhead" },
} }
local work = { id = "work", name = "Studio", threads = {
    { id = "a", from = "Pat", subject = "Lighting", body = "Spare bulb" },
} }
return { id = "desk", accounts = { home, work }, fastmail = true }
"#;

fn window(source: &str) -> tempfile::TempDir {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount "window-1" end }"#,
    );
    write(
        user.path(),
        "mods/window-1/main.luau",
        &format!(
            r#"
local mail = use "mail-workspace"
local function props(state)
    {source}
end
return mod {{
    init = function() return {{}} end,
    update = function(state, msg) state.new = msg end,
    view = function(state) return mail(props(state)) end,
}}
"#
        ),
    );
    user
}

fn open(dir: &Path, memory: &Memory) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = crate::Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(crate::AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        }),
        None,
        dir.to_owned(),
    );
    let ws = Workspace::open_with(roots, false, Some(Box::new(memory.clone())));
    tree(&ws);
    ws
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(MAIL, &|_| true, &|_, _| None).unwrap()
}

fn click(ws: &mut Workspace, label: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .rev()
        .find(|node| node.local_message && node.name == label)
        .unwrap_or_else(|| panic!("Missing {label} in {}", tree.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(MAIL, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("{label} takes no click")
    };
    ws.dispatch(&owner, &action);
}

fn fill(ws: &mut Workspace, field: &str, value: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| node.role == "textbox" && node.name == field)
        .unwrap_or_else(|| panic!("Missing {field} in {}", tree.lines()));
    let Ok(Acting::Fill {
        owner,
        change: Some(change),
        text,
        ..
    }) = ws.view_act(
        MAIL,
        &|_| true,
        &node.reference,
        &ViewAct::Fill(value.into()),
    )
    else {
        panic!("Cannot edit {field}")
    };
    ws.send(&owner, &owner, Input::message(&change, &text));
}

fn data(value: &Value) -> Data {
    match value {
        Value::Null => Data::Nil,
        Value::Bool(b) => (*b).into(),
        Value::String(s) => s.as_str().into(),
        Value::Number(n) => Data::Integer(n.as_i64().unwrap()),
        Value::Array(list) => Data::List(list.iter().map(data).collect()),
        Value::Object(o) => Data::map(o.iter().map(|(k, v)| (k.clone(), data(v)))),
    }
}

fn tell(ws: &mut Workspace, event: Value) {
    ws.send(MAIL, MAIL, data(&event));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn conversations_search_folders_and_account_scoping() {
    let dir = window(LOCAL);
    let mut ws = open(dir.path(), &Memory::default());
    let view = tree(&ws).lines();
    for phrase in [
        "Use [indigo]",
        "Ready to print?",
        "proof.pdf",
        "12.4 kB",
        "application/pdf",
        "Dinner",
    ] {
        assert!(view.contains(phrase), "missing {phrase} in {view}");
    }
    click(&mut ws, "Find correspondence");
    let view = tree(&ws).lines();
    assert!(
        view.contains("Stationery") && !view.contains("Dinner"),
        "{view}"
    );
    fill(
        &mut ws,
        "Search mailbox",
        "from:RAE [indigo] has:attachment file:proof",
    );
    let view = tree(&ws).lines();
    assert!(
        view.contains("Ready to print?") && !view.contains("Stationery"),
        "{view}"
    );
    fill(&mut ws, "Search mailbox", "[missing");
    assert!(tree(&ws).lines().contains("No matching conversations"));
    click(&mut ws, "Orders");
    assert!(tree(&ws).lines().contains("New letterhead"));
    click(&mut ws, "Inbox");
    click(&mut ws, "Archive conversation");
    assert!(!tree(&ws).lines().contains("New poster"));
    click(&mut ws, "Studio");
    assert!(tree(&ws).lines().contains("Spare bulb"));
    click(&mut ws, "Personal");
    click(&mut ws, "Archive");
    click(&mut ws, "Move to inbox");
    click(&mut ws, "Inbox");
    assert!(tree(&ws).lines().contains("New poster"));
    assert!(ws.take_outbox().iter().all(|(to, ..)| to != "accounts"));
}

#[test]
fn reply_and_compose_reopen_as_unsent_local_drafts() {
    let dir = window(LOCAL);
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    click(&mut ws, "Reply");
    let view = tree(&ws).lines();
    assert!(
        view.contains("alex@example.org") && view.contains("Re: New poster"),
        "{view}"
    );
    fill(&mut ws, "Write a message…", "Looks good!");
    click(&mut ws, "Save & close");
    click(&mut ws, "Studio");
    click(&mut ws, "Drafts");
    assert!(tree(&ws).lines().contains("No drafts"));
    click(&mut ws, "Compose");
    fill(&mut ws, "To", "lee@example.org");
    fill(&mut ws, "Subject", "Studio visit");
    fill(&mut ws, "Write a message…", "Thursday?");
    assert!(
        ws.take_outbox()
            .iter()
            .all(|(_, from, _)| !from.starts_with(MAIL))
    );
    ws.flush();
    drop(ws);
    let mut ws = open(dir.path(), &memory);
    click(&mut ws, "Drafts");
    let view = tree(&ws).lines();
    assert!(
        view.contains("Looks good!") && !view.contains("Thursday?"),
        "{view}"
    );
    tell(&mut ws, json!({"resume":1}));
    click(&mut ws, "Discard");
    click(&mut ws, "Keep editing");
    click(&mut ws, "Discard");
    click(&mut ws, "Delete draft");
    assert!(tree(&ws).lines().contains("No drafts"));
    click(&mut ws, "Studio");
    click(&mut ws, "Drafts");
    assert!(tree(&ws).lines().contains("Thursday?"));
}

#[test]
fn layouts_and_refresh_do_not_hold_stale_mail() {
    let dir = window(&LOCAL.replace("return { id", r#"if state.new then home.threads = { { id = "a", from = "Lee", subject = "New arrival", body = "Fresh snapshot" } } end
return { id"#));
    let mut ws = open(dir.path(), &Memory::default());
    tell(&mut ws, json!({"layout":"rows"}));
    click(&mut ws, "Jo · Dinner");
    assert!(tree(&ws).lines().contains("Meet at seven"));
    click(&mut ws, "Back to list");
    tell(&mut ws, json!({"layout":"top"}));
    click(&mut ws, "Next conversation");
    assert!(tree(&ws).lines().contains("Meet at seven"));
    tell(&mut ws, json!({"measured":true, "width":390}));
    click(&mut ws, "Accounts and folders");
    click(&mut ws, "Inbox");
    ws.send(WINDOW, WINDOW, true.into());
    let view = tree(&ws).lines();
    assert!(
        view.contains("New arrival") && !view.contains("Dinner"),
        "{view}"
    );
}

const MANY: &str = r#"
local threads = {}
for i = 1, 400 do
    table.insert(threads,{ id = tostring(i), from = "Ada", subject = "Parcel " .. i, body = "Tracking " .. i })
end
return { id = "desk", threads = threads }
"#;

#[test]
fn scrolling_large_inboxes_evaluates_only_the_list_window() {
    let dir = window(MANY);
    let mut ws = open(dir.path(), &Memory::default());
    let first = tree(&ws).lines();
    assert!(first.contains("Parcel 1") && !first.contains("Parcel 400"));
    let views = ws.views_run();
    assert!(ws.set_list_window(MAIL, "threads", ListWindow {
        start: 390,
        len: 10
    }));
    assert_eq!(ws.views_run(), views);
    assert!(tree(&ws).lines().contains("Parcel 400"));
    fill(&mut ws, "Search mailbox", "body:400");
    assert!(tree(&ws).lines().contains("Tracking 400"));
}

#[test]
#[ignore = "manual timings for 400 supplied conversations"]
fn mail_view_cost() {
    let dir = window(MANY);
    let mut ws = open(dir.path(), &Memory::default());
    ws.set_list_window(MAIL, "threads", ListWindow { start: 0, len: 12 });
    for operation in ["open", "search"] {
        let mut samples = Vec::new();
        for i in 1..=32 {
            let event = if operation == "open" {
                json!({"open":i.to_string()})
            } else {
                json!({"msg":"search","value":(["","body:3","Ada","Parcel 22"][i%4])})
            };
            let start = std::time::Instant::now();
            ws.send(MAIL, MAIL, data(&event));
            samples.push(start.elapsed());
        }
        samples.sort();
        println!(
            "{operation} median {:?}, p95 {:?}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        );
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    }
}

fn request(ws: &mut Workspace, step: &str) -> Data {
    let mut asks = ws
        .take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == "accounts");
    let (_, owner, msg) = asks.next().expect("missing consent-gated request");
    assert!(asks.next().is_none(), "duplicate account request");
    assert_eq!(owner, LIVE);
    let req = msg.get("request").unwrap();
    assert_eq!(req.get("account"), Some(&"fastmail".into()));
    let text = format!("{req:?}");
    assert!(
        text.contains(step) && !text.contains("/set") && !text.contains("Submission"),
        "{text}"
    );
    msg.get("id").unwrap().clone()
}

fn answer(ws: &mut Workspace, step: &str, body: Value) {
    let id = request(ws, step);
    ws.send(
        "provider:accounts",
        LIVE,
        Data::map([
            ("reply", id),
            ("status", Data::Integer(200)),
            ("ok", true.into()),
            ("body", data(&body)),
        ]),
    );
    tree(ws);
}

#[test]
fn only_the_connected_reader_talks_to_accounts_and_mail_never_enters_saved_state() {
    let dir = window(LOCAL);
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    assert!(ws.slot(LIVE).is_none());
    click(&mut ws, "Fastmail");
    let view = tree(&ws).lines();
    assert!(
        view.contains("Read only") && !view.contains("Compose"),
        "{view}"
    );
    answer(
        &mut ws,
        "/jmap/session",
        json!({"primaryAccounts":{"urn:ietf:params:jmap:mail":"secret-account"}}),
    );
    answer(
        &mut ws,
        "Mailbox/query",
        json!({"methodResponses":[["Mailbox/query",{"ids":["secret-inbox"]},"a"]]}),
    );
    answer(
        &mut ws,
        "inMailbox",
        json!({"methodResponses":[["Email/get",{"list":[{
        "id":"e1","subject":"private subject", "from":[{"name":"Ava","email":"secret@example.org"}],
        "receivedAt":"2026-04-18T10:12:00Z","preview":"private preview", "hasAttachment":true
    }]},"rows"]]}),
    );
    let view = format!("{:?}", ws.slot(LIVE).unwrap().view().unwrap());
    let (_, tail) = view.split_once("id: \"list-").unwrap();
    let list = format!("{LIVE}/listing#list-{}", tail.split_once('"').unwrap().0);
    ws.send(&list, &list, data(&json!({"open":"e1"})));
    answer(
        &mut ws,
        "fetchTextBodyValues",
        json!({"methodResponses":[["Email/get",{"list":[{
        "id":"e1","subject":"private subject","from":[{"name":"Ava","email":"secret@example.org"}],
        "textBody":[{"partId":"part","type":"text/plain"}], "bodyValues":{"part":{"value":"private message"}},
        "attachments":[{"name":"private.pdf","size":1900}]
    }]},"a"]]}),
    );
    let view = format!("{:?}", ws.slot(&list).unwrap().view().unwrap());
    assert!(view.contains("private message") && view.contains("private.pdf"));
    ws.flush();
    tell(
        &mut ws,
        json!({"msg":"live-search","value":"from:private-query"}),
    );
    answer(
        &mut ws,
        "/jmap/session",
        json!({"primaryAccounts":{"urn:ietf:params:jmap:mail":"secret-account"}}),
    );
    request(&mut ws, "oldest");
    ws.flush();
    for owner in [MAIL, LIVE] {
        let saved = format!("{:?}", ws.slot(owner).unwrap().state());
        assert!(
            !saved.contains("private") && !saved.contains("secret"),
            "{saved}"
        );
    }
    let saved = format!("{:?}", memory.0.borrow().0);
    assert!(
        !saved.contains("private") && !saved.contains("secret"),
        "{saved}"
    );
    click(&mut ws, "Personal");
    assert!(ws.slot(LIVE).is_none());
    assert!(!tree(&ws).lines().contains("private"));
}

#[test]
fn direct_fastmail_respects_denial_and_ignores_provider_redirects() {
    let dir = window(r#"return {id = "desk",account = "fastmail",to = "parent"}"#);
    let mut ws = open(dir.path(), &Memory::default());
    let id = request(&mut ws, "/jmap/session");
    ws.send(
        "provider:accounts",
        LIVE,
        Data::map([("reply", id), ("error", "Access declined".into())]),
    );
    let view = format!("{:?}", ws.slot(LIVE).unwrap().view().unwrap());
    assert!(view.contains("Access declined"), "{view}");
    assert!(ws.take_outbox().iter().all(|(to, ..)| to != "accounts"));
}

#[test]
fn long_unicode_mail_and_drafts_do_not_overflow_text_labels() {
    let dir = window(
        r#"
        return { id = "desk", threads = {
            { id = "long", from = "Maria", subject = "Notes", body = string.rep("東京", 3000) .. "last line" },
        } }
    "#,
    );
    let mut ws = open(dir.path(), &Memory::default());
    let view = format!("{:?}", ws.slot(MAIL).unwrap().view().unwrap());
    assert!(view.contains("last line") && !view.contains('�'));
    click(&mut ws, "Compose");
    fill(&mut ws, "Write a message…", &"東京".repeat(3000));
    click(&mut ws, "Save & close");
    assert!(tree(&ws).lines().contains("東京"));
}

#[test]
fn the_window_cannot_impersonate_a_click_to_switch_to_fastmail() {
    let dir = window(LOCAL);
    let mut ws = open(dir.path(), &Memory::default());
    ws.send(WINDOW, MAIL, data(&json!({"account":"fastmail"})));
    assert!(ws.slot(LIVE).is_none());
    assert!(ws.take_outbox().iter().all(|(to, ..)| to != "accounts"));
    assert!(
        ws.problems()
            .iter()
            .any(|(who, error)| *who == WINDOW && error.to_string().contains("guarded"))
    );
}
