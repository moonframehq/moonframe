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
    assert!(shown.contains("Agents can't get an SSH key"));
    assert!(!shown.contains("stay in the Keychain"));
}

#[test]
fn the_agents_ssh_key_is_a_row_to_copy_and_to_limit() {
    // The largest the provider gives: Luau must neither round nor refuse it.
    const ID: i64 = (1 << 53) - 1;
    let (_dir, mut ws) = page();
    assert!(!lines(&ws).contains("SSH"));
    let public = "ssh-ed25519 AAAA agents-of-me";
    let hosts = |names: &[&str]| Data::List(names.iter().map(|name| (*name).into()).collect());
    let made = Data::map([
        ("id", Data::Integer(ID)),
        ("name", "AGENT_SSH_KEY".into()),
        ("secret", false.into()),
        ("shown", "/keys/agent".into()),
        ("scope", Data::map([("kind", "everywhere".into())])),
        (
            "ssh",
            Data::map([
                ("public", public.into()),
                ("hosts", hosts(&["me@web1", "db"])),
                ("waiting", hosts(&["deploy@web1.example"])),
                ("path", "/keys/agent".into()),
            ]),
        ),
    ]);
    let env = [
        ("vars", Data::List(vec![made])),
        ("open_keyring", true.into()),
    ];
    ws.set_host("env", Data::map(env));
    let shown = lines(&ws);
    assert!(shown.contains("1 host to confirm") && !shown.contains("/keys/agent"));
    tell(&mut ws, Data::map([("edit", Data::Integer(ID))]));
    let shown = lines(&ws);
    assert!(shown.contains(public) && shown.contains("Copy public key"));
    assert!(shown.contains("can read the keyring while it is unlocked"));
    assert!(shown.contains("deploy@web1.example") && shown.contains("Confirm"));
    // Hosts not touched are not sent: an agent may have noted one since.
    tell(&mut ws, "save".into());
    let sent = asked(&mut ws);
    assert!(sent[0].get("save").unwrap().get("hosts").is_none());
    let reopen = |ws: &mut Workspace, sent: &Data| {
        tell(
            ws,
            Data::map([
                ("saved", Data::Integer(ID)),
                ("request", sent.get("request").unwrap().clone()),
            ]),
        );
        tell(ws, Data::map([("edit", Data::Integer(ID))]));
    };
    reopen(&mut ws, &sent[0]);
    let settle = |keep: bool| {
        Data::map([
            ("settle", "deploy@web1.example".into()),
            ("id", Data::Integer(ID)),
            ("keep", keep.into()),
        ])
    };
    tell(&mut ws, settle(false));
    let sent = asked(&mut ws);
    let host = sent[0].get("host").unwrap();
    assert_eq!(host.get("name"), Some(&"deploy@web1.example".into()));
    assert_eq!(host.get("keep"), Some(&false.into()));
    tell(&mut ws, field("hosts", "me@web1, db  db2"));
    tell(&mut ws, "save".into());
    let sent = asked(&mut ws);
    let save = sent[0].get("save").unwrap();
    assert_eq!(save.get("id"), Some(&Data::Integer(ID)));
    assert_eq!(save.get("hosts"), Some(&hosts(&["me@web1", "db", "db2"])));
    assert!(save.get("value").is_none());
    reopen(&mut ws, &sent[0]);
    // Cleared, they are still sent; an empty table is a map to the provider.
    tell(&mut ws, field("hosts", ""));
    tell(&mut ws, "save".into());
    let sent = asked(&mut ws);
    let save = sent[0].get("save").unwrap();
    assert_eq!(save.get("hosts"), Some(&Data::Map(Default::default())));
}

#[test]
fn signing_is_opt_in_and_the_public_key_is_ready_to_copy() {
    let (_dir, mut ws) = page();
    assert!(!lines(&ws).contains("Set up signing"));
    ws.set_host(
        "env",
        Data::map([
            ("commit_signing", true.into()),
            ("open_keyring", true.into()),
        ]),
    );
    assert!(lines(&ws).contains("Set up signing"));
    tell(&mut ws, "add-gpg".into());
    assert!(lines(&ws).contains("Create signing key"));
    let email = "dev@example.com";
    tell(&mut ws, field("value", email));
    tell(&mut ws, field("folder", "/work"));
    tell(&mut ws, "save".into());
    assert!(asked(&mut ws).is_empty());
    tell(&mut ws, "acknowledge".into());
    tell(&mut ws, "save".into());
    let sent = asked(&mut ws);
    let save = sent[0].get("save").unwrap();
    assert_eq!(save.get("acknowledge"), Some(&true.into()));
    assert_eq!(save.get("gpg"), Some(&email.into()));
    let scope = save.get("scope").unwrap();
    assert_eq!(scope.get("folder"), Some(&"/work".into()));
    let key = Data::map([
        ("id", Data::Integer(3)),
        ("name", "AGENT_GPG_KEY".into()),
        ("scope", scope.clone()),
        ("shown", "ABCDEF".into()),
        ("secret", false.into()),
        (
            "gpg",
            Data::map([
                ("public", "certificate".into()),
                ("fingerprint", "ABCDEF".into()),
                ("email", email.into()),
            ]),
        ),
    ]);
    ws.set_host(
        "env",
        Data::map([
            ("vars", Data::List(vec![key])),
            ("open_keyring", true.into()),
            ("commit_signing", true.into()),
        ]),
    );
    tell(
        &mut ws,
        Data::map([
            ("saved", Data::Integer(3)),
            ("request", sent[0].get("request").unwrap().clone()),
        ]),
    );
    let shown = lines(&ws);
    assert!(
        shown.contains("Copy public key") && shown.contains("ABCDEF"),
        "{shown}"
    );
    assert!(shown.contains("unlocked keyring") && !shown.contains("Set up signing"));
    assert!(shown.contains("Back up revocation certificate"));
    pick(&mut ws, "Back up revocation certificate");
    assert_eq!(
        asked(&mut ws)[0].get("export_revocation"),
        Some(&Data::Integer(3))
    );
    tell(&mut ws, "save".into());
    let sent = asked(&mut ws);
    assert!(sent[0].get("save").unwrap().get("gpg").is_none());
    tell(&mut ws, Data::map([("menu", Data::Integer(3))]));
    assert!(lines(&ws).contains("Back up revocation certificate"));
    tell(&mut ws, Data::map([("delete", Data::Integer(3))]));
    let sent = asked(&mut ws);
    assert_eq!(sent[0].get("delete"), Some(&Data::Integer(3)));
    assert!(sent[0].get("confirmed").is_none());
}

#[test]
fn delayed_save_cannot_steal_the_signing_draft() {
    let (_dir, mut ws) = page();
    tell(&mut ws, Data::map([("edit", Data::Integer(1))]));
    tell(&mut ws, "save".into());
    let old = asked(&mut ws)[0].get("request").unwrap().clone();
    ws.set_host(
        "env",
        Data::map([
            ("commit_signing", true.into()),
            ("open_keyring", true.into()),
        ]),
    );
    tell(&mut ws, "add-gpg".into());
    tell(&mut ws, field("value", "dev@example.com"));
    tell(&mut ws, field("folder", "/work"));
    tell(&mut ws, "save".into());
    assert!(asked(&mut ws).is_empty());
    tell(&mut ws, "acknowledge".into());
    tell(
        &mut ws,
        Data::map([("saved", Data::Integer(1)), ("request", old)]),
    );
    tell(&mut ws, "save".into());
    let sent = asked(&mut ws);
    let save = sent[0].get("save").unwrap();
    assert!(save.get("id").is_none());
    assert_eq!(save.get("gpg"), Some(&"dev@example.com".into()));
    assert_eq!(save.get("acknowledge"), Some(&true.into()));
}

#[test]
fn an_unavailable_agent_can_be_removed() {
    let (_dir, mut ws) = page();
    let scope = Data::map([
        ("kind", "agents".into()),
        ("agents", Data::List(vec!["codex".into(), "retired".into()])),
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
    tell(&mut ws, Data::map([("agent", "retired".into())]));
    tell(&mut ws, "save".into());
    let sent = asked(&mut ws);
    let scope = sent[0].get("save").unwrap().get("scope").unwrap();
    assert_eq!(scope.get("agents"), Some(&Data::List(vec!["codex".into()])));
}

#[test]
fn the_settings_page_can_only_open_the_native_review() {
    let (_dir, mut ws) = page();
    let pending = |id| Data::map([("pending_commit", Data::Integer(id))]);
    ws.set_host("env", pending(42));
    assert!(!lines(&ws).contains("Sign this commit"));
    pick(&mut ws, "Review commit");
    let sent = ws.take_outbox();
    assert_eq!(sent[0].1, FORM);
    assert_eq!(sent[0].2.get("review_commit"), Some(&Data::Integer(42)));
    let review = Data::map([
        ("id", Data::Integer(42)),
        ("decision", Data::Integer(77)),
        ("body", "tree abc".into()),
        ("agent", "codex".into()),
        ("folder", "/work".into()),
        ("fingerprint", "ABC".into()),
        ("digest", "123".into()),
    ]);
    tell(&mut ws, Data::map([("review", review)]));
    assert!(!lines(&ws).contains("tree abc"));
    assert!(!lines(&ws).contains("Sign this commit"));
    assert!(asked(&mut ws).is_empty());
    ws.set_host("env", pending(43));
    assert!(!lines(&ws).contains("Sign this commit"));
}
