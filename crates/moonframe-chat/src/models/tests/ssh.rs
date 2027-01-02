//! The real native page adapter and SSH client with a synthetic saved host.
//! PATH contains only these three fixtures. No network or real account files.
use {
    super::*,
    crate::tests::{host, replies},
    std::{
        env, fs,
        os::unix::fs::PermissionsExt,
        process::Command,
        time::{Duration, Instant},
    },
};

const SSH: &str = r#"#!/bin/sh
set -eu
if [ "$1" = "-G" ]; then
    printf 'user demo\nhostname fixture.invalid\nport 22\nuserknownhostsfile %s/known\nidentityfile none\n' "$HOME"
    exit 0
fi
case "$*" in *fixture-only*) exit 1 ;; esac
for arg; do script=$arg; done
exec /bin/sh -c "$script"
"#;

const HELPER: &str = r#"#!/bin/sh
set -eu
test "$SHEPRD_PROVIDER_REMOTE_PROFILE" = simple
printf '{"version":1,"capability":"manage-providers","profile":"simple","nonce":"%s"}\n' "$SHEPRD_PROVIDER_REMOTE_NONCE"
IFS= read -r line
case "$line" in
    *'"op":"snapshot"'*) ;;
    *'"op":"oauth_manual"'*)
        echo '{"version":1,"event":"login","url":"https://auth.openai.com/oauth/authorize?state=fixture","code":"","expires_in":60}'
        IFS= read -r line
        : > "$HOME/received-callback" ;;
    *'"op":"test"'*)
        case "$line" in *'"key":"fixture-only"'*) ;; *) exit 2 ;; esac
        echo '{"version":1,"event":"progress","message":"fixture-only"}'
        : > "$HOME/tested" ;;
    *) exit 2 ;;
esac
echo '{"version":1,"event":"result","snapshot":{"profile":"simple","revision":5,"catalog":[],"providers":[],"imports":[{"source":"env:TEST","label":"Test","audience":"https://fixture.invalid","kind":"test"}]}}'
"#;

#[test]
fn dispatch_requires_a_live_grant_and_a_saved_target_after_approval() {
    let Some(path) = env::var_os("MOONFRAME_SSH_FIXTURE") else {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        for (name, script) in [
            ("ssh", SSH),
            ("ssh-keygen", "#!/bin/sh\n/bin/cat \"$HOME/known\"\n"),
            ("sheprd-acp", HELPER),
        ] {
            let path = home.join(name);
            fs::write(&path, script).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let status = Command::new(env::current_exe().unwrap())
            .env_clear()
            .env("PATH", &home)
            .env("HOME", &home)
            .env("TMPDIR", &home)
            .env("MOONFRAME_SSH_FIXTURE", &home)
            .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
            .status()
            .unwrap();
        assert!(status.success() && home.join("tested").exists());
        return;
    };
    assert_eq!(env::var_os("PATH").as_ref(), Some(&path));
    assert_eq!(env::var_os("HOME").as_ref(), Some(&path));
    let home = std::path::PathBuf::from(path);
    assert_eq!(fs::read_to_string(home.join("ssh")).unwrap(), SSH);
    fs::write(
        home.join("known"),
        "fixture.invalid ssh-ed25519 synthetic\n",
    )
    .unwrap();
    let catalog = home.join(".local/state/herdr/client/endpoints.json");
    fs::create_dir_all(catalog.parent().unwrap()).unwrap();
    let id = "1234567890abcdef1234567890abcdef";
    let saved = json!({"version":1,"ssh":[
        {"id":id,"label":"Lab","target":"demo@box","session":"dev","enabled":true}
    ]});
    fs::write(&catalog, saved.to_string()).unwrap();
    assert_eq!(remote::choices()[0]["target"], "demo@box");
    moonframe_providers::set_profile("simple");
    let (host, seen) = host(r#"{"models":"settings-models"}"#, &home);
    let mut chats = Chats::default();
    chats.program = Some(home.join("no-local-helper"));
    lock(&chats.state).agents.push("moltis".into());
    let binding = json!({"token":"grant","target":"demo@box","id":id});
    let mut call = |mut msg: Value| {
        msg["remote"] = binding.clone();
        chats.manage_models(&host, PAGE, &msg);
        let start = Instant::now();
        loop {
            let answers = replies(&seen);
            assert!(!format!("{answers:?}").contains("fixture-only"));
            let callback = msg["op"] == "callback";
            if let Some(event) = answers.into_iter().find(|e| {
                e["ticket"] == msg["ticket"]
                    && e["event"] != "progress"
                    && (!callback || e["event"] != "login")
            }) {
                break event;
            }
            assert!(start.elapsed() < Duration::from_secs(6));
            thread::sleep(Duration::from_millis(10));
        }
    };
    let snapshot = call(json!({"op":"snapshot","authorize":true,"ticket":"grant"}));
    assert_eq!(snapshot["snapshot"]["revision"], 5, "{snapshot}");
    assert!(snapshot["snapshot"].get("imports").is_none());
    let test = |ticket: &str| json!({"op":"test","revision":5,"ticket":ticket,"draft":{"kind":"custom","key":"fixture-only"}});
    assert_eq!(call(test("first"))["event"], "result");
    assert!(home.join("tested").exists());
    let login = call(json!({"op":"oauth_manual","revision":5,"ticket":"pending",
        "draft":{"kind":"openai-codex"}}));
    assert_eq!(login["event"], "login", "{login}");
    fs::remove_file(catalog).unwrap();
    let denied = call(json!({"op":"callback","ticket":"pending","input":"fixture-only"}));
    assert_eq!(denied["code"], "scope", "{denied}");
    assert!(!home.join("received-callback").exists());
    assert_eq!(call(test("after-removal"))["code"], "scope");
}
