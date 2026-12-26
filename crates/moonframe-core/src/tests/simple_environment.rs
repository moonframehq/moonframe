//! Settings' Environment page in Simple (`components/simple-environment`):
//! what it asks the `env` provider for, and what it does with the answers.
//! The provider decides (crates/moonframe-env).
use super::{simple_plugins::simple, *};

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

#[test]
fn an_import_asks_about_what_a_program_may_run() {
    let (_dir, mut ws) = page();
    let text = "A=1\nEDITOR=vi";
    tell(&mut ws, "show-import".into());
    tell(&mut ws, field("import", text));
    tell(&mut ws, "import".into());
    assert_eq!(asked(&mut ws), [Data::map([("import", text.into())])]);
    let asks = || Data::map([("asks", Data::List(vec!["EDITOR".into()]))]);
    tell(&mut ws, asks());
    assert!(lines(&ws).contains("A program may run what these say: EDITOR"));
    // Another text is asked about anew.
    tell(&mut ws, field("import", "B=2"));
    assert!(!lines(&ws).contains("A program may run"));
    tell(&mut ws, field("import", text));
    tell(&mut ws, asks());
    tell(&mut ws, Data::map([("import", "leave".into())]));
    assert_eq!(asked(&mut ws), [Data::map([
        ("import", text.into()),
        ("risky", "leave".into())
    ])]);
    let done = [
        ("imported", Data::Integer(1)),
        ("errors", Data::List(vec![])),
    ];
    tell(&mut ws, Data::map(done));
    let shown = lines(&ws);
    assert!(shown.contains("Imported 1.") && !shown.contains("A program may run"));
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
