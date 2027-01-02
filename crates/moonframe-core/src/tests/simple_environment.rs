//! Settings' Environment page in Simple (`components/simple-environment`):
//! what it asks the `env` provider for, and what it does with the answers.
//! The provider decides (crates/moonframe-env).
use {
    super::{simple_plugins::simple, *},
    crate::{Acting, ViewAct},
};

const PAGE: &str = "settings-environment";
const FORM: &str = "settings-environment/simple-environment#page";

fn env() -> Data {
    let everywhere = || Data::map([("kind", "everywhere".into())]);
    let var = |id, name: &str, shown: &str| {
        Data::map([
            ("id", Data::Integer(id)),
            ("name", name.into()),
            ("secret", true.into()),
            ("shown", shown.into()),
            ("scope", everywhere()),
        ])
    };
    let Data::Map(mut refused) = var(2, "GIT_PAGER", "••••••••") else {
        unreachable!()
    };
    let why = "GIT_PAGER could make Git run a command";
    refused.insert("refused".to_owned(), why.into());
    let vars = vec![var(1, "TOKEN", "••••••••"), Data::Map(refused)];
    Data::map([("vars", Data::List(vars))])
}

fn page() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(&[]);
    ws.set_host("env", env());
    ws.take_outbox();
    (dir, ws)
}

fn tell(ws: &mut Workspace, msg: Data) {
    ws.send(FORM, FORM, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn lines(ws: &Workspace) -> String {
    ws.view_tree(PAGE, &|_| true, &|_, _| None).unwrap().lines()
}

/// What went to the provider since the last call.
fn asked(ws: &mut Workspace) -> Vec<Data> {
    ws.take_outbox()
        .into_iter()
        .map(|(_, _, msg)| msg)
        .collect()
}

fn field(name: &str, value: &str) -> Data {
    Data::map([("field", name.into()), ("value", value.into())])
}

/// Presses `button` and gives the number of the import it sent.
fn import(ws: &mut Workspace, button: Data, text: &str, risky: Option<&str>) -> Data {
    tell(ws, button);
    let sent = asked(ws);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].get("import"), Some(&text.into()));
    assert_eq!(sent[0].get("risky"), risky.map(Data::from).as_ref());
    sent[0].get("request").unwrap().clone()
}

fn asks(request: &Data) -> Data {
    let names = Data::List(vec!["EDITOR".into()]);
    Data::map([("asks", names), ("request", request.clone())])
}

fn imported(count: i64, request: &Data) -> Data {
    Data::map([
        ("imported", Data::Integer(count)),
        ("errors", Data::List(vec![])),
        ("request", request.clone()),
    ])
}

const ASKING: &str = "A program may run what some of these say: EDITOR";

#[test]
fn an_import_asks_about_what_a_program_may_run() {
    let (_dir, mut ws) = page();
    let text = "A=1\nEDITOR=vi";
    tell(&mut ws, "show-import".into());
    tell(&mut ws, field("import", text));
    let request = import(&mut ws, "import".into(), text, None);
    tell(&mut ws, asks(&request));
    assert!(lines(&ws).contains(ASKING));
    let leave = Data::map([("import", "leave".into())]);
    let request = import(&mut ws, leave, text, Some("leave"));
    tell(&mut ws, imported(1, &request));
    let shown = lines(&ws);
    assert!(shown.contains("Imported 1.") && !shown.contains(ASKING));
    assert!(!shown.contains("Paste a .env file"));
}

#[test]
fn an_answer_about_an_earlier_text_leaves_the_new_one_alone() {
    let (_dir, mut ws) = page();
    tell(&mut ws, "show-import".into());
    tell(&mut ws, field("import", "EDITOR=vi"));
    let old = import(&mut ws, "import".into(), "EDITOR=vi", None);
    tell(&mut ws, field("import", "B=2"));
    tell(&mut ws, asks(&old));
    assert!(!lines(&ws).contains(ASKING));
    // It was imported all the same, which is said; the new text stays.
    tell(&mut ws, imported(1, &old));
    let shown = lines(&ws);
    assert!(shown.contains("Imported 1.") && shown.contains("Paste a .env file"));
    let new = import(&mut ws, "import".into(), "B=2", None);
    assert_ne!(old, new);
    // Closed before its answer: nothing opens again.
    tell(&mut ws, "cancel".into());
    tell(&mut ws, asks(&new));
    tell(&mut ws, "show-import".into());
    assert!(!lines(&ws).contains(ASKING));
}

#[test]
fn a_secret_made_plain_asks_for_its_value_and_says_why() {
    let (_dir, mut ws) = page();
    tell(&mut ws, Data::map([("edit", Data::Integer(1))]));
    tell(&mut ws, "secret".into());
    tell(&mut ws, "save".into());
    let sent = asked(&mut ws);
    let save = sent[0].get("save").unwrap();
    assert_eq!(save.get("secret"), Some(&false.into()));
    assert!(save.get("value").is_none());
    let why = "type its value again to make it plain";
    tell(&mut ws, Data::map([("error", why.into())]));
    assert!(lines(&ws).contains(why));
}

#[test]
fn a_name_no_longer_taken_says_it_is_not_given() {
    let (_dir, ws) = page();
    assert_eq!(lines(&ws).matches("Not given").count(), 1);
}

#[test]
fn a_rows_menu_deletes_it_at_once() {
    let (_dir, mut ws) = page();
    tell(&mut ws, Data::map([("edit", Data::Integer(1))]));
    assert!(!lines(&ws).contains("Delete"));
    tell(&mut ws, Data::map([("menu", Data::Integer(1))]));
    assert!(lines(&ws).contains("Delete"));
    let delete = Data::map([("delete", Data::Integer(1))]);
    tell(&mut ws, delete.clone());
    assert_eq!(asked(&mut ws), vec![delete]);
    // The menu and the editor of what is gone are closed.
    let shown = lines(&ws);
    assert!(!shown.contains("Delete") && !shown.contains("Save"));
}

#[test]
fn an_empty_page_shows_examples_until_something_is_added() {
    let (_dir, mut ws) = page();
    assert!(!lines(&ws).contains("GITHUB_TOKEN"));
    ws.set_host("env", Data::map([("vars", Data::List(vec![]))]));
    let shown = lines(&ws);
    assert!(shown.contains("GITHUB_TOKEN") && shown.contains("Add variable"));
    assert!(!shown.contains("Secrets 0"));
    tell(&mut ws, "add".into());
    assert!(!lines(&ws).contains("GITHUB_TOKEN"));
    // Some may be kept, so nothing stands in for them.
    tell(&mut ws, "cancel".into());
    let unread = Data::map([("vars", Data::List(vec![])), ("unread", "locked".into())]);
    ws.set_host("env", unread);
    assert!(!lines(&ws).contains("GITHUB_TOKEN"));
}

#[test]
fn a_filter_left_on_does_not_hide_the_first_variable_added() {
    let (_dir, mut ws) = page();
    tell(&mut ws, field("query", "nothing"));
    assert!(!lines(&ws).contains("TOKEN"));
    ws.set_host("env", Data::map([("vars", Data::List(vec![]))]));
    tell(&mut ws, "add".into());
    ws.set_host("env", env());
    assert!(lines(&ws).contains("TOKEN"));
}

/// Clicks the row of the open menu called `label`.
fn pick(ws: &mut Workspace, label: &str) {
    let tree = ws.view_tree(PAGE, &|_| true, &|_, _| None).unwrap();
    let node = tree.nodes.iter().find(|node| node.name.trim() == label);
    let reference = &node
        .unwrap_or_else(|| panic!("no {label}: {}", tree.lines()))
        .reference;
    let acting = ws.view_act(PAGE, &|_| true, reference, &ViewAct::Click);
    let Ok(Acting::Send { owner, action }) = acting else {
        panic!("{label} takes no click");
    };
    ws.dispatch(&owner, &action);
}

#[test]
fn edit_in_a_rows_menu_never_closes_its_editor() {
    let (_dir, mut ws) = page();
    let menu = || Data::map([("menu", Data::Integer(1))]);
    tell(&mut ws, menu());
    pick(&mut ws, "Edit");
    assert!(lines(&ws).contains("Save"));
    tell(&mut ws, field("value", "typed"));
    tell(&mut ws, menu());
    pick(&mut ws, "Edit");
    let shown = lines(&ws);
    assert!(shown.contains("Save") && !shown.contains("Copy name"));
    tell(&mut ws, "save".into());
    let sent = asked(&mut ws);
    let save = sent[0].get("save").unwrap();
    assert_eq!(save.get("value"), Some(&"typed".into()));
}

#[test]
fn a_build_with_no_keychain_says_where_secrets_are() {
    let (_dir, mut ws) = page();
    let shown = lines(&ws);
    assert!(shown.contains("Secrets stay in the Keychain") && !shown.contains("development build"));
    // Also before anything was added.
    let env = [("vars", Data::List(Vec::new())), ("in_file", true.into())];
    ws.set_host("env", Data::map(env));
    let shown = lines(&ws);
    assert!(shown.contains("This development build can't use the Keychain"));
    assert!(!shown.contains("stay in the Keychain"));
}

#[test]
fn an_unavailable_agent_can_be_removed() {
    let (_dir, mut ws) = page();
    let scope = Data::map([
        ("kind", "agents".into()),
        (
            "agents",
            Data::List(vec!["codex".into(), "moltis".into(), "retired".into()]),
        ),
    ]);
    let var = Data::map([
        ("name", "TOKEN".into()),
        ("shown", "••••".into()),
        ("secret", true.into()),
        ("id", Data::Integer(4)),
        ("scope", scope),
    ]);
    ws.set_host("env", Data::map([("vars", Data::List(vec![var]))]));
    tell(&mut ws, Data::map([("edit", Data::Integer(4))]));
    assert!(lines(&ws).contains("retired (unavailable)"));
    assert!(lines(&ws).contains("Lumen (unavailable)"));
    pick(&mut ws, "retired (unavailable)");
    tell(&mut ws, "save".into());
    let sent = asked(&mut ws);
    let scope = sent[0].get("save").unwrap().get("scope").unwrap();
    assert_eq!(
        scope.get("agents"),
        Some(&Data::List(vec!["codex".into(), "moltis".into()]))
    );
}

#[test]
fn an_agents_key_is_a_row_that_opens_security() {
    let (_dir, mut ws) = page();
    let hosts = |names: &[&str]| Data::List(names.iter().map(|name| (*name).into()).collect());
    let ssh = Data::map([
        ("public", "ssh-ed25519 AAAA".into()),
        ("hosts", hosts(&["db"])),
        ("waiting", hosts(&["web"])),
    ]);
    let key = Data::map([
        ("id", Data::Integer(9)),
        ("name", "AGENT_SSH_KEY".into()),
        ("secret", false.into()),
        ("shown", "/keys/agent".into()),
        ("scope", Data::map([("kind", "everywhere".into())])),
        ("ssh", ssh),
    ]);
    ws.set_host("env", Data::map([("vars", Data::List(vec![key]))]));
    let shown = lines(&ws);
    assert!(shown.contains("1 host to confirm") && !shown.contains("/keys/agent"));
    // Nothing here edits it, even asked to.
    tell(&mut ws, Data::map([("edit", Data::Integer(9))]));
    assert!(!lines(&ws).contains("Save"));
    ws.take_requests();
    pick(
        &mut ws,
        "AGENT_SSH_KEY. 1 host to confirm. Given everywhere. Change in Security",
    );
    let asked = ws.take_requests();
    assert!(
        format!("{asked:?}").contains("settings-security"),
        "{asked:?}"
    );
}

#[test]
fn a_row_says_who_gets_it_and_never_which_folder() {
    let (_dir, mut ws) = page();
    let scopes = [
        Data::map([("kind", "everywhere".into())]),
        Data::map([("kind", "folder".into()), ("folder", "/work/acme".into())]),
        Data::map([
            ("kind", "agents".into()),
            ("agents", Data::List(vec!["codex".into(), "moltis".into()])),
        ]),
    ];
    let vars = scopes.into_iter().enumerate().map(|(id, scope)| {
        Data::map([
            ("id", Data::Integer(i64::try_from(id).unwrap())),
            ("name", format!("VAR_{id}").into()),
            ("secret", true.into()),
            ("shown", "••••".into()),
            ("scope", scope),
        ])
    });
    ws.set_host("env", Data::map([("vars", Data::List(vars.collect()))]));
    let tree = ws.view_tree(PAGE, &|_| true, &|_, _| None).unwrap();
    let names: Vec<_> = tree.nodes.iter().map(|node| node.name.as_str()).collect();
    for name in [
        "Edit VAR_0. Given everywhere",
        "Edit VAR_1. Given in one folder",
        "Edit VAR_2. Given only to codex, Lumen",
    ] {
        assert!(names.contains(&name), "{name}: {names:?}");
    }
}
