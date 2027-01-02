//! Settings' Security page in Simple (`components/simple-security`): what it
//! asks the `env` provider for about the keys made for agents, and what it
//! does with the answers. The provider decides (crates/moonframe-env).
use crate::{
    Acting, Data, Platform, ViewAct, WindowState, Workspace, tests::simple_plugins::simple,
};

const PAGE: &str = "settings-security";
const FORM: &str = "settings-security/simple-security#page";
const PUBLIC: &str = "ssh-ed25519 AAAA agents-of-me";
const EMAIL: &str = "dev@example.com";
/// The largest the provider gives: Luau must neither round nor refuse it.
const SSH: i64 = (1 << 53) - 1;
const GPG: i64 = 3;

fn list(names: &[&str]) -> Data {
    Data::List(names.iter().map(|name| (*name).into()).collect())
}

fn everywhere() -> Data {
    Data::map([("kind", "everywhere".into())])
}

fn ssh_key(hosts: &[&str], waiting: &[&str]) -> Data {
    let ssh = Data::map([
        ("public", PUBLIC.into()),
        ("hosts", list(hosts)),
        ("waiting", list(waiting)),
    ]);
    Data::map([
        ("id", Data::Integer(SSH)),
        ("name", "AGENT_SSH_KEY".into()),
        ("secret", false.into()),
        ("shown", "/keys/agent".into()),
        ("scope", everywhere()),
        ("ssh", ssh),
    ])
}

fn gpg_key() -> Data {
    let gpg = Data::map([
        ("public", "certificate".into()),
        (
            "fingerprint",
            "7F3A91C25D0E48B6A1F42C9D6E07B3580D1A94EF".into(),
        ),
        ("email", EMAIL.into()),
    ]);
    Data::map([
        ("id", Data::Integer(GPG)),
        ("name", "AGENT_GPG_KEY".into()),
        ("secret", false.into()),
        ("shown", "7F3A91C25D0E48B6A1F42C9D6E07B3580D1A94EF".into()),
        ("scope", everywhere()),
        ("gpg", gpg),
    ])
}

fn security_window(platform: Platform) -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(&[]);
    ws.set_window(WindowState {
        platform,
        size: Some((680, 480)),
        ..WindowState::default()
    });
    (dir, ws)
}

/// The page on Linux, where any program can read the keyring, with `keys`.
fn page(keys: Vec<Data>) -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = security_window(Platform::Linux);
    show(&mut ws, keys);
    ws.take_outbox();
    (dir, ws)
}

fn show(ws: &mut Workspace, keys: Vec<Data>) {
    let env = [
        ("vars", Data::List(keys)),
        ("commit_signing", true.into()),
        ("open_keyring", true.into()),
    ];
    ws.set_host("env", Data::map(env));
}

fn tell(ws: &mut Workspace, msg: Data) {
    ws.send(FORM, FORM, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn lines(ws: &Workspace) -> String {
    ws.view_tree(PAGE, &|_| true, &|_, _| None).unwrap().lines()
}

/// The one message sent since the last call.
fn asked(ws: &mut Workspace) -> Data {
    let mut sent = ws.take_outbox();
    assert_eq!(sent.len(), 1, "{sent:?}");
    let (_, from, msg) = sent.remove(0);
    assert_eq!(from, FORM);
    msg
}

fn field(name: &str, value: &str) -> Data {
    Data::map([("field", name.into()), ("value", value.into())])
}

fn about(what: &str, id: i64) -> Data {
    Data::map([(what, Data::Integer(id))])
}

fn answer(sent: &Data, name: &'static str, with: Data) -> Data {
    let request = sent.get("request").unwrap().clone();
    Data::map([(name, with), ("request", request)])
}

fn click(ws: &mut Workspace, label: &str) {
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
fn before_any_key_each_card_says_what_makes_one() {
    let (_dir, mut ws) = page(vec![]);
    let shown = lines(&ws);
    assert!(shown.contains("No key yet") && shown.contains("Set up signing"));
    assert!(!shown.contains("Copy public key"));
    // Some may be kept, so neither says there is none.
    let unread = [("vars", list(&[])), ("unread", "locked".into())];
    ws.set_host("env", Data::map(unread));
    let shown = lines(&ws);
    assert!(shown.contains("can't be read: locked") && shown.contains("Try again"));
    assert!(!shown.contains("No key yet") && !shown.contains("GPG signing key"));
}

#[test]
fn windows_omits_the_empty_ssh_card_and_follows_signing_capability() {
    let (_dir, mut ws) = security_window(Platform::Windows);
    ws.set_host("env", Data::map([("vars", list(&[]))]));
    let shown = lines(&ws);
    assert!(!shown.contains("SSH key") && !shown.contains("No key yet"));
    assert!(shown.contains("GPG signing key") && shown.contains("can't be signed"));
    assert!(!shown.contains("Set up signing"));

    // The provider controls signing availability independently of the SSH card.
    ws.set_host(
        "env",
        Data::map([("vars", list(&[])), ("commit_signing", true.into())]),
    );
    let shown = lines(&ws);
    assert!(!shown.contains("SSH key") && !shown.contains("No key yet"));
    assert!(shown.contains("Set up signing") && !shown.contains("can't be signed"));
}

#[test]
fn a_build_with_no_keychain_makes_no_key() {
    let (_dir, mut ws) = page(vec![]);
    ws.set_host("env", Data::map([("in_file", true.into())]));
    let shown = lines(&ws);
    assert!(shown.contains("Agents can't get an SSH key"));
    assert!(!shown.contains("Set up signing") && !shown.contains("No key yet"));
}

#[test]
fn hosts_are_added_and_removed_one_at_a_time() {
    let (_dir, mut ws) = page(vec![ssh_key(&["me@web1", "db"], &[])]);
    let shown = lines(&ws);
    assert!(shown.contains(PUBLIC) && shown.contains("Copy public key"));
    assert!(shown.contains("can read the unlocked keyring"));
    click(&mut ws, "Add host");
    tell(&mut ws, field("host", "db2, db3"));
    click(&mut ws, "Add");
    let sent = asked(&mut ws);
    let save = sent.get("save").unwrap();
    assert_eq!(save.get("id"), Some(&Data::Integer(SSH)));
    assert_eq!(save.get("name"), Some(&"AGENT_SSH_KEY".into()));
    assert_eq!(save.get("scope"), Some(&everywhere()));
    let all = list(&["me@web1", "db", "db2", "db3"]);
    assert_eq!(save.get("hosts"), Some(&all));
    // Refused, what was typed stays; another save's answer changes nothing.
    tell(&mut ws, answer(&sent, "error", "not a host".into()));
    assert!(lines(&ws).contains("not a host") && lines(&ws).contains("db2, db3"));
    click(&mut ws, "Add");
    let again = asked(&mut ws);
    tell(&mut ws, answer(&sent, "saved", Data::Integer(SSH)));
    assert!(lines(&ws).contains("db2, db3"));
    tell(&mut ws, answer(&again, "saved", Data::Integer(SSH)));
    assert!(!lines(&ws).contains("db2, db3") && lines(&ws).contains("Add host"));

    let remove = |host: &str| Data::map([("remove_host", host.into()), ("id", Data::Integer(SSH))]);
    tell(&mut ws, remove("db"));
    let sent = asked(&mut ws);
    let left = list(&["me@web1"]);
    assert_eq!(sent.get("save").unwrap().get("hosts"), Some(&left));
    tell(&mut ws, answer(&sent, "saved", Data::Integer(SSH)));
    show(&mut ws, vec![ssh_key(&["me@web1"], &[])]);
    // The last one too; an empty table is a map to the provider.
    tell(&mut ws, remove("me@web1"));
    let none = Data::Map(Default::default());
    assert_eq!(
        asked(&mut ws).get("save").unwrap().get("hosts"),
        Some(&none)
    );
}

#[test]
fn a_host_an_agent_names_waits_for_the_user() {
    let (_dir, mut ws) = page(vec![ssh_key(&[], &["deploy@web1.example"])]);
    let shown = lines(&ws);
    assert!(shown.contains("deploy@web1.example") && shown.contains("Not on a host yet"));
    for (button, keep) in [("Dismiss", false), ("Confirm", true)] {
        click(&mut ws, button);
        let sent = asked(&mut ws);
        let host = sent.get("host").unwrap();
        assert_eq!(host.get("id"), Some(&Data::Integer(SSH)));
        assert_eq!(host.get("name"), Some(&"deploy@web1.example".into()));
        assert_eq!(host.get("keep"), Some(&keep.into()));
    }
    tell(&mut ws, Data::map([("error", "the key is gone".into())]));
    assert!(lines(&ws).contains("the key is gone"));
}

#[test]
fn who_gets_a_key_changes_without_touching_its_hosts() {
    let (_dir, mut ws) = page(vec![ssh_key(&["db"], &[])]);
    tell(&mut ws, about("menu", SSH));
    click(&mut ws, "Change who gets it");
    assert!(!lines(&ws).contains("Delete key"));
    click(&mut ws, "A folder");
    tell(&mut ws, field("folder", "/work"));
    click(&mut ws, "Save");
    let sent = asked(&mut ws);
    let save = sent.get("save").unwrap();
    let scope = save.get("scope").unwrap();
    assert_eq!(scope.get("kind"), Some(&"folder".into()));
    assert_eq!(scope.get("folder"), Some(&"/work".into()));
    // Not sent, as one may have been confirmed since.
    assert!(save.get("hosts").is_none() && save.get("gpg").is_none());
    tell(&mut ws, answer(&sent, "saved", Data::Integer(SSH)));
    assert!(!lines(&ws).contains("Save"));
}

#[test]
fn signing_is_opt_in_and_asks_first_where_the_keyring_is_open() {
    let (_dir, mut ws) = page(vec![]);
    click(&mut ws, "Set up signing");
    tell(&mut ws, field("email", EMAIL));
    tell(&mut ws, field("folder", "/work"));
    tell(&mut ws, "save".into());
    assert!(ws.take_outbox().is_empty());
    tell(&mut ws, "acknowledge".into());
    click(&mut ws, "Create GPG key");
    let sent = asked(&mut ws);
    let save = sent.get("save").unwrap();
    assert!(save.get("id").is_none());
    assert_eq!(save.get("gpg"), Some(&EMAIL.into()));
    assert_eq!(save.get("acknowledge"), Some(&true.into()));
    let folder = save.get("scope").unwrap().get("folder");
    assert_eq!(folder, Some(&"/work".into()));
    // Waiting for the native dialog, a second press asks nothing.
    tell(&mut ws, "save".into());
    assert!(ws.take_outbox().is_empty());
    show(&mut ws, vec![gpg_key()]);
    tell(&mut ws, answer(&sent, "saved", Data::Integer(GPG)));
    let shown = lines(&ws);
    assert!(shown.contains("GPG signing key") && shown.contains(EMAIL));
    // As `gpg --fingerprint` groups it.
    assert!(shown.contains("7F3A 91C2 5D0E 48B6 A1F4 2C9D 6E07 B358 0D1A 94EF"));
    assert!(!shown.contains("Set up signing") && !shown.contains("Create GPG key"));
}

#[test]
fn a_signing_key_is_backed_up_and_deleted_from_its_card() {
    let (_dir, mut ws) = page(vec![gpg_key()]);
    click(&mut ws, "Back up revocation certificate");
    assert_eq!(asked(&mut ws), about("export_revocation", GPG));
    tell(&mut ws, about("copied", GPG));
    assert!(lines(&ws).contains("Revocation certificate copied"));
    tell(&mut ws, about("menu", GPG));
    click(&mut ws, "Delete key");
    // The provider asks in its own dialog: nothing here says yes for it.
    assert_eq!(asked(&mut ws), about("delete", GPG));
    assert!(!lines(&ws).contains("Delete key"));
}

#[test]
fn a_late_answer_leaves_a_new_draft_alone() {
    let (_dir, mut ws) = page(vec![ssh_key(&[], &[])]);
    tell(&mut ws, about("edit", SSH));
    tell(&mut ws, "save".into());
    let old = asked(&mut ws);
    click(&mut ws, "Set up signing");
    tell(&mut ws, field("email", EMAIL));
    tell(&mut ws, "acknowledge".into());
    tell(&mut ws, answer(&old, "saved", Data::Integer(SSH)));
    tell(&mut ws, "save".into());
    let sent = asked(&mut ws);
    let save = sent.get("save").unwrap();
    assert!(save.get("id").is_none());
    assert_eq!(save.get("gpg"), Some(&EMAIL.into()));
}

#[test]
fn removing_a_host_preserves_unsent_input() {
    let (_dir, mut ws) = page(vec![ssh_key(&["web", "db"], &[])]);
    let remove = |ws: &mut Workspace, host: &str| {
        tell(
            ws,
            Data::map([("remove_host", host.into()), ("id", Data::Integer(SSH))]),
        );
        let sent = asked(ws);
        tell(ws, answer(&sent, "saved", Data::Integer(SSH)));
    };
    click(&mut ws, "Set up signing");
    tell(&mut ws, field("email", EMAIL));
    remove(&mut ws, "web");
    show(&mut ws, vec![ssh_key(&["db"], &[])]);
    assert!(lines(&ws).contains(EMAIL));
    click(&mut ws, "Cancel");
    click(&mut ws, "Add host");
    tell(&mut ws, field("host", "new-host"));
    remove(&mut ws, "db");
    show(&mut ws, vec![ssh_key(&[], &[])]);
    assert!(lines(&ws).contains("new-host"));
}

#[test]
fn an_unrelated_error_does_not_finish_a_signing_save() {
    let (_dir, mut ws) = page(vec![ssh_key(&[], &["web"])]);
    click(&mut ws, "Set up signing");
    tell(&mut ws, field("email", EMAIL));
    tell(&mut ws, "acknowledge".into());
    click(&mut ws, "Create GPG key");
    let sent = asked(&mut ws);
    click(&mut ws, "Confirm");
    assert!(asked(&mut ws).get("host").is_some());
    tell(&mut ws, Data::map([("error", "host gone".into())]));
    assert!(lines(&ws).contains("host gone"));
    tell(&mut ws, "save".into());
    assert!(ws.take_outbox().is_empty());
    tell(&mut ws, answer(&sent, "error", "creation failed".into()));
    let shown = lines(&ws);
    assert!(
        shown
            .split_once("GPG signing key")
            .unwrap()
            .1
            .contains("creation failed")
    );
    assert!(shown.contains(EMAIL));
    click(&mut ws, "Create GPG key");
    assert!(asked(&mut ws).get("save").is_some());
}

#[test]
fn review_errors_stay_above_the_cards_after_the_commit_leaves() {
    let (_dir, mut ws) = page(vec![gpg_key()]);
    ws.set_host(
        "env",
        Data::map([
            ("vars", Data::List(vec![gpg_key()])),
            ("pending_commit", Data::Integer(42)),
        ]),
    );
    tell(&mut ws, about("edit", GPG));
    click(&mut ws, "Review commit");
    assert_eq!(asked(&mut ws), about("review_commit", 42));
    show(&mut ws, vec![gpg_key()]);
    tell(&mut ws, Data::map([("error", "signing failed".into())]));
    let shown = lines(&ws);
    assert!(
        shown
            .split_once("SSH key")
            .unwrap()
            .0
            .contains("signing failed")
    );
}

#[test]
fn the_page_can_only_open_the_native_review() {
    let (_dir, mut ws) = page(vec![]);
    ws.set_host("env", about("pending_commit", 42));
    click(&mut ws, "Review commit");
    assert_eq!(asked(&mut ws), about("review_commit", 42));
    let review = Data::map([
        ("id", Data::Integer(42)),
        ("decision", Data::Integer(77)),
        ("body", "tree abc".into()),
    ]);
    tell(&mut ws, Data::map([("review", review)]));
    let shown = lines(&ws);
    assert!(!shown.contains("tree abc") && !shown.contains("Sign this commit"));
    assert!(ws.take_outbox().is_empty());
}

#[test]
fn an_ssh_key_is_created_from_the_page() {
    let (_dir, mut ws) = page(vec![]);
    click(&mut ws, "Create SSH key");
    let sent = asked(&mut ws);
    assert_eq!(sent.get("make_ssh"), Some(&true.into()));
    // One press, one key.
    tell(&mut ws, "make-ssh".into());
    assert!(ws.take_outbox().is_empty());
    tell(
        &mut ws,
        answer(&sent, "error", "the keyring is locked".into()),
    );
    assert!(lines(&ws).contains("the keyring is locked"));

    click(&mut ws, "Create SSH key");
    let sent = asked(&mut ws);
    show(&mut ws, vec![ssh_key(&[], &[])]);
    tell(&mut ws, answer(&sent, "saved", Data::Integer(SSH)));
    // Made, it asks for the host right away.
    assert!(lines(&ws).contains("Your host, as you give it to ssh"));
}

#[test]
fn a_typed_host_gives_the_command_that_puts_the_key_there() {
    let (_dir, mut ws) = page(vec![ssh_key(&[], &[])]);
    click(&mut ws, "Add host");
    let mut offered = |typed: &str| {
        tell(&mut ws, field("host", typed));
        let shown = lines(&ws);
        shown.contains("Copy command").then_some(shown)
    };
    let command = format!(
        r#"ssh deploy@web1 'umask 077; mkdir -p ~/.ssh; grep -qs "^[[:space:]]*[^#[:space:]].*AAAA" ~/.ssh/authorized_keys || printf "\n%s\n" "{PUBLIC}" >> ~/.ssh/authorized_keys'"#
    );
    let one = offered("deploy@web1").unwrap();
    // As the tree writes a text.
    assert!(one.contains(&format!("{command:?}")), "{one}");
    let two = offered("web1, me@fe80::1").unwrap();
    assert!(
        two.contains("ssh web1 '") && two.contains("; ssh me@fe80::1 '"),
        "{two}"
    );
    // Nothing that a shell or ssh would take for more than a host.
    for typed in [
        "",
        "-oProxyCommand=x",
        "me@-x",
        "web1;id",
        "$(id)",
        "a'b",
        "web1:22",
        "a@b@c",
    ] {
        assert!(offered(typed).is_none(), "{typed}");
    }
}

#[test]
fn cancelling_the_native_dialog_is_no_error_and_keeps_what_was_typed() {
    let (_dir, mut ws) = page(vec![]);
    click(&mut ws, "Set up signing");
    tell(&mut ws, field("email", EMAIL));
    tell(&mut ws, "acknowledge".into());
    click(&mut ws, "Create GPG key");
    let sent = asked(&mut ws);
    let before = lines(&ws);
    tell(&mut ws, answer(&sent, "cancelled", true.into()));
    assert!(
        lines(&ws).contains(EMAIL) && !lines(&ws).to_lowercase().contains("cancelled"),
        "{before}"
    );
    // It can be asked for again.
    click(&mut ws, "Create GPG key");
    let sent = asked(&mut ws);
    tell(
        &mut ws,
        answer(&sent, "error", "closed without an answer".into()),
    );
    assert!(lines(&ws).contains("closed without an answer"));
}
