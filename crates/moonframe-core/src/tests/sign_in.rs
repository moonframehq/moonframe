//! The shipped sign-in, drawn by the starter's forge mod, through real
//! instance routing: what it sends the provider, and that nothing typed into
//! a secret field is kept.

use super::*;

const FORM: &str = "forge/sign-in#forge-github";
const TOKEN: &str = "ghp_example_token_value";

fn map(fields: &[(&str, Data)]) -> Data {
    Data::map(
        fields
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone())),
    )
}

/// The forge mod with its dialog open, signed out of GitHub.
fn fixture() -> (tempfile::TempDir, Workspace) {
    let dir = app(&[(
        "forge",
        include_str!("../../../../app/mods/forge/main.luau"),
    )]);
    write(
        dir.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount "forge" end }"#,
    );
    let components = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/components");
    for name in [
        "avatar",
        "dialog",
        "diff-counts",
        "forge-account",
        "forge-pr",
        "forge-sign-in",
        "kbd",
        "loading",
        "pr-badge",
        "sign-in",
    ] {
        write(
            dir.path(),
            &format!("components/{name}.luau"),
            &fs::read_to_string(components.join(format!("{name}.luau"))).unwrap(),
        );
    }
    let mut workspace = Workspace::open(dir.path(), false);
    auth(&mut workspace, "signed_out");
    workspace.send("forge", "forge", map(&[("account", "github".into())]));
    workspace.take_outbox();
    healthy(&workspace);
    (dir, workspace)
}

fn healthy(workspace: &Workspace) {
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
}

fn auth(workspace: &mut Workspace, status: &str) {
    let auth = map(&[
        ("status", status.into()),
        ("host", "github.com".into()),
        ("device", Data::Bool(true)),
        ("cli", Data::Bool(true)),
    ]);
    workspace.set_host("github", map(&[("auth", auth)]));
}

fn say(workspace: &mut Workspace, fields: &[(&str, Data)]) {
    workspace.send(FORM, FORM, map(fields));
    healthy(workspace);
}

fn yes(key: &str) -> (&str, Data) {
    (key, Data::Bool(true))
}

/// What the provider was sent: once, by the form.
fn sent(workspace: &mut Workspace) -> Data {
    let mut out = workspace.take_outbox();
    assert_eq!(out.len(), 1, "{out:?}");
    let (provider, from, message) = out.remove(0);
    assert_eq!((provider.as_str(), from.as_str()), ("github", FORM));
    message
}

fn state(workspace: &Workspace, module: &str) -> String {
    format!("{:?}", workspace.slot(module).unwrap().state().unwrap())
}

fn paste(workspace: &mut Workspace) {
    say(workspace, &[("open", "token".into())]);
    say(workspace, &[
        ("field", "token".into()),
        yes("secret"),
        ("value", TOKEN.into()),
    ]);
}

#[test]
fn a_pasted_token_goes_to_the_provider_and_is_kept_nowhere() {
    let (_dir, mut workspace) = fixture();
    say(&mut workspace, &[("open", "token".into())]);
    // Nothing typed: nothing to send.
    say(&mut workspace, &[yes("send")]);
    assert!(workspace.take_outbox().is_empty());

    paste(&mut workspace);
    assert!(!state(&workspace, FORM).contains(TOKEN));
    let tree = workspace.view_tree("forge", &|_| true, &|_, _| None);
    assert!(!format!("{tree:?}").contains(TOKEN));

    say(&mut workspace, &[yes("send")]);
    assert_eq!(sent(&mut workspace), map(&[("token", TOKEN.into())]));
    // Sent once: the form is empty again, so Enter sends no second one.
    say(&mut workspace, &[yes("send")]);
    assert!(workspace.take_outbox().is_empty());
}

#[test]
fn leaving_the_form_forgets_what_was_typed() {
    let (_dir, mut workspace) = fixture();
    paste(&mut workspace);
    say(&mut workspace, &[yes("back")]);
    say(&mut workspace, &[("open", "token".into())]);
    say(&mut workspace, &[yes("send")]);
    assert!(workspace.take_outbox().is_empty());
}

#[test]
fn each_way_in_sends_what_the_provider_takes() {
    let (_dir, mut workspace) = fixture();
    say(&mut workspace, &[("start", "device".into())]);
    assert_eq!(
        sent(&mut workspace),
        map(&[yes("sign_in"), ("method", "device".into())])
    );
    say(&mut workspace, &[yes("stop")]);
    assert_eq!(sent(&mut workspace), map(&[yes("cancel")]));
    say(&mut workspace, &[("start", "cli".into())]);
    assert_eq!(sent(&mut workspace), map(&[yes("use_cli")]));
    say(&mut workspace, &[yes("leave")]);
    assert_eq!(sent(&mut workspace), map(&[yes("sign_out")]));
}

#[test]
fn only_a_finished_sign_in_closes_the_dialog() {
    let (_dir, mut workspace) = fixture();
    let open = |workspace: &Workspace| state(workspace, "forge").contains("Bool(true)");
    assert!(open(&workspace));
    let reply = |workspace: &mut Workspace, fields: &[(&str, Data)]| {
        let mut fields = fields.to_vec();
        fields.push(("reply", "sign_in".into()));
        workspace.send("provider:github", FORM, map(&fields));
        healthy(workspace);
    };
    // A code is up: the user still has to enter it.
    reply(&mut workspace, &[
        yes("ok"),
        yes("pending"),
        ("action", "sign_in".into()),
    ]);
    assert!(open(&workspace));
    reply(&mut workspace, &[
        ("ok", Data::Bool(false)),
        ("action", "sign_in".into()),
        ("error", "declined".into()),
    ]);
    assert!(open(&workspace));
    assert!(state(&workspace, FORM).contains("declined"));
    reply(&mut workspace, &[yes("ok"), ("action", "sign_out".into())]);
    assert!(open(&workspace), "signing out keeps it open");
    reply(&mut workspace, &[
        yes("ok"),
        ("action", "sign_in".into()),
        ("login", "alex".into()),
    ]);
    assert!(!open(&workspace));
}
