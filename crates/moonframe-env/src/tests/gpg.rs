//! From a Settings request to a Git signature, using an in-memory keyring.

use {
    super::ssh::{Fixture, chat},
    crate::{
        Answer, Body, SigningPrompt,
        agents::{self, Listens},
        offer_chats,
        provider::Keep,
        words_of,
    },
    base64::{Engine as _, engine::general_purpose::STANDARD},
    moonframe_core::Data,
    moonframe_providers::{Handle, mcp::socket},
    pgp::composed::{Deserializable, SignedPublicKey},
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::{path::Path, process::Command, sync::Arc, thread, time::Duration},
};

const EMAIL: &str = "dev@example.com";
const COMMIT: &str = "tree 0123456789012345678901234567890123456789\nauthor Other <author@example.com> 1700000000 +0100\ncommitter Dev <dev@example.com> 1700000001 -0800\n\nMessage\n";

thread_local! {
    static DIALOG: std::cell::RefCell<Option<SigningPrompt>> = const { std::cell::RefCell::new(None) };
    static COPIED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// What the native host was last given for the clipboard.
fn copied() -> Option<String> {
    COPIED.with(|copied| copied.take())
}

fn native(own: &mut Fixture, message: Value, answer: Answer) -> Arc<crate::Question> {
    let host = Handle::new("env", &own.root, Data::Nil, Arc::new(|_| {}));
    native_on(own, &host, message, answer)
}

/// The dialog that `message` opens.
fn open(own: &mut Fixture, host: &Handle, message: Value) -> SigningPrompt {
    own.env.show =
        Some(|request| DIALOG.with(|dialog| assert!(dialog.replace(Some(request)).is_none())));
    own.env.copy = Some(|text| COPIED.with(|copied| *copied.borrow_mut() = Some(text)));
    let reply = own.env.request(host, "settings-environment", message);
    assert!(reply.is_none(), "{reply:?}");
    DIALOG.with(|dialog| dialog.take().unwrap())
}

fn native_on(
    own: &mut Fixture,
    host: &Handle,
    message: Value,
    answer: Answer,
) -> Arc<crate::Question> {
    let prompt = open(own, host, message);
    let question = prompt.question;
    if let Some(id) = own.env.snapshot()["pending_commit"].as_u64() {
        let forged = json!({"decide_commit":id,"decision":id,"approve":true,"confirmed":true});
        assert!(
            own.env
                .request(host, "settings-environment", forged)
                .is_none()
        );
        own.env.finish_prompt(host);
        assert_eq!(own.env.snapshot()["pending_commit"], id);
    }
    (prompt.finish)(answer);
    own.env.finish_prompt(host);
    question
}

fn setup() -> Value {
    json!({"save":{"gpg": EMAIL, "acknowledge":true, "scope":{"kind":"agents","agents":["codex"]}}})
}

fn create(own: &mut Fixture) -> u64 {
    native(own, setup(), Answer::Approved);
    own.env.vars[0].id
}

#[test]
fn only_a_native_confirmation_can_manage_the_signing_key() {
    let mut own = Fixture::new("native");
    let host = Handle::new("env", &own.root, Data::Nil, Arc::new(|_| {}));
    let failed = own
        .env
        .request(&host, "settings-environment", setup())
        .unwrap();
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("native signing dialog")
    );
    native(&mut own, setup(), Answer::Cancelled);
    assert!(own.record.privates().is_empty());
    let id = create(&mut own);
    let saved = own.env.vars[0].to_kept();
    native(
        &mut own,
        json!({"save":{"id":id,"name":"AGENT_GPG_KEY","scope":{"kind":"everywhere"}}}),
        Answer::Cancelled,
    );
    native(
        &mut own,
        json!({"delete":id,"confirmed":true}),
        Answer::Cancelled,
    );
    assert_eq!(own.env.vars[0].to_kept(), saved);
    assert!(
        own.env
            .manage(&json!({"export_revocation":id}))
            .unwrap()
            .get("revocation")
            .is_none()
    );
}

#[test]
fn malformed_signing_scope_cannot_default_to_everywhere() {
    let mut own = Fixture::new("scope");
    create(&mut own);
    let mut row = own.env.vars[0].to_kept();
    for scope in [
        json!({}),
        json!({"kind":false}),
        json!({"kind":"agents","agents":["codex",42]}),
        json!({"kind":"everywhere","agents":["codex"]}),
    ] {
        row["scope"] = scope;
        own.record
            .set_private(
                "agent gpg settings",
                Some(&SecretString::from(row.to_string())),
            )
            .unwrap();
        own.env.load();
        assert!(own.env.snapshot()["unread"].is_string());
    }
}

#[test]
fn only_the_certificate_and_fingerprint_are_shared() {
    let mut own = Fixture::new("certificate");
    assert!(
        own.save(json!({"gpg":"bad\n<id@example.com>", "acknowledge":true, "scope":{}}))["error"]
            .is_string()
    );
    #[cfg(target_os = "linux")]
    assert!(
        own.save(json!({"gpg": EMAIL,"scope":{}}))["error"]
            .as_str()
            .unwrap()
            .contains("Acknowledge")
    );
    let id = create(&mut own);
    let var = &own.env.vars[0];
    let key = var.gpg.as_ref().unwrap();
    assert_eq!(
        crate::pair(var),
        ("AGENT_GPG_KEY".into(), key.fingerprint.clone())
    );
    assert!(
        key.public
            .starts_with("-----BEGIN PGP PUBLIC KEY BLOCK-----")
    );
    let secret = own.record.private(&key.name()).unwrap().unwrap();
    let secret = secret.expose_secret().lines().next().unwrap();
    assert!(!own.env.snapshot().to_string().contains(secret));
    // An old build can rewrite the entire variables record without
    // seeing or losing signing metadata.
    own.record.save(&"{\"vars\":[]}".to_owned().into()).unwrap();
    own.env.load();
    assert_eq!(own.env.vars[0].id, id);
    // Declined, the keyring is not read and nothing is copied.
    native(&mut own, json!({"export_revocation":id}), Answer::Cancelled);
    assert!(copied().is_none());
    let prompt = native(&mut own, json!({"export_revocation":id}), Answer::Approved);
    let named = format!("{:?}", prompt.body);
    assert!(!named.contains("BEGIN PGP") && !named.contains("\\n"));
    let armor = copied().unwrap();
    let armor = armor.as_str();
    let (key, _) = SignedPublicKey::from_armor_single(armor.as_bytes()).unwrap();
    key.verify_bindings().unwrap();
    assert!(!key.details.revocation_signatures.is_empty());
    assert!(!own.env.snapshot().to_string().contains(armor));
    assert!(!own.root.exists());
    assert!(
        words_of(&own.env.vars, None, "codex", true)
            .unwrap()
            .contains("gpg_key")
    );
    assert!(
        !words_of(&own.env.vars, None, "claude", true)
            .unwrap()
            .contains("gpg_key")
    );
    assert!(own.save(json!({"gpg": EMAIL, "acknowledge":true, "scope":{}}))["error"].is_string());
    assert!(own.env.manage(&json!({"delete":id})).unwrap()["error"].is_string());
    native(&mut own, json!({"delete":id}), Answer::Approved);
    assert!(own.record.privates().is_empty());
}

#[test]
fn ordinary_variables_cannot_restore_a_deleted_signing_key() {
    let mut own = Fixture::new("gpg-record");
    let id = create(&mut own);
    let row = own.env.vars[0].to_kept();
    native(&mut own, json!({"delete":id}), Answer::Approved);
    let old = json!({"vars":[row]}).to_string();
    own.record.save(&old.into()).unwrap();
    own.env.load();
    assert!(own.env.vars.is_empty());
}

/// A keyring that takes the signing row but not the key it names.
struct NoKey(super::ssh::Record);

impl Keep for NoKey {
    fn keyring(&self) -> bool {
        true
    }

    fn load(&self) -> Result<Option<SecretString>, String> {
        self.0.load()
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        self.0.save(record)
    }

    fn private(&self, name: &str) -> Result<Option<SecretString>, String> {
        self.0.private(name)
    }

    fn set_private(&self, name: &str, private: Option<&SecretString>) -> Result<(), String> {
        if name.starts_with("gpg ") && private.is_some() {
            return Err("the keyring is full".into());
        }
        self.0.set_private(name, private)
    }
}

#[test]
fn a_key_that_cannot_be_kept_leaves_no_row_and_no_key() {
    let record = super::ssh::Record::default();
    let mut own = Fixture::kept("no-key", Some(Box::new(NoKey(record.clone()))));
    native(&mut own, setup(), Answer::Approved);
    assert!(own.env.vars.is_empty());
    assert!(record.privates().is_empty());
    own.env.load();
    assert!(own.env.vars.is_empty());
    assert!(own.env.snapshot().get("unread").is_none());
}

#[test]
fn a_chat_has_one_commit_awaiting_review_at_a_time() {
    let _serial = super::CHAT_TEST.lock().unwrap();
    let mut own = Fixture::new("queue");
    std::fs::create_dir_all(&own.root).unwrap();
    let host = Handle::new("env", &own.root, Data::Nil, Arc::new(|_| {}));
    own.env.listen(Listens::start(&host).unwrap());
    offer_chats(|| vec![chat("codex")]);
    create(&mut own);
    let told = ask(&mut own);
    let (path, line) = request(&own, &told, COMMIT);
    let first = thread::spawn(move || socket::ask(&path, &line).unwrap());
    let pending = |own: &Fixture| own.env.snapshot()["pending_commit"].as_u64();
    while pending(&own).is_none() {
        own.env.answer_agents();
        thread::sleep(Duration::from_millis(5));
    }
    let id = pending(&own).unwrap();
    // Asking again, without the review `ask` would give.
    let path = agents::address(&own.root, None);
    let again =
        thread::spawn(move || socket::ask(&path, &json!({"tool":"gpg_key"}).to_string()).unwrap());
    while !again.is_finished() {
        own.env.answer_agents();
        thread::sleep(Duration::from_millis(5));
    }
    let told: Value = serde_json::from_str(&again.join().unwrap()).unwrap();
    let (path, line) = request(&own, told["text"].as_str().unwrap(), COMMIT);
    let second = thread::spawn(move || socket::ask(&path, &line).unwrap());
    while !second.is_finished() {
        own.env.answer_agents();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(second.join().unwrap().contains("already awaiting review"));
    assert_eq!(own.env.snapshot()["pending_commit"], id);
    // A review that closed on its own decides nothing: it can be opened again.
    let told = told_after(&mut own, json!({"review_commit":id}), Answer::Unanswered);
    assert!(told[0]["error"].as_str().unwrap().contains("Try again"));
    assert_eq!(own.env.snapshot()["pending_commit"], id);
    native(&mut own, json!({"review_commit":id}), Answer::Cancelled);
    assert!(first.join().unwrap().contains("declined"));
    // One whose time ran out meanwhile can't be.
    let told = ask(&mut own);
    let (path, line) = request(&own, &told, COMMIT);
    let third = thread::spawn(move || socket::ask(&path, &line).unwrap());
    while pending(&own).is_none() {
        own.env.answer_agents();
        thread::sleep(Duration::from_millis(5));
    }
    let id = pending(&own).unwrap();
    let (host, sent) = heard(&own);
    let prompt = open(&mut own, &host, json!({"review_commit":id}));
    own.env.expire_commits();
    (prompt.finish)(Answer::Unanswered);
    own.env.finish_prompt(&host);
    let told = sent.try_recv().unwrap();
    assert!(
        told["error"]
            .as_str()
            .unwrap()
            .contains("no longer waiting")
    );
    own.env.answer_agents();
    assert!(third.join().unwrap().contains("timed out"));
    offer_chats(Vec::new);
}

/// What the page is told when the dialog for `message` ends with `answer`.
fn told_after(own: &mut Fixture, message: Value, answer: Answer) -> Vec<Value> {
    let (host, sent) = heard(own);
    native_on(own, &host, message, answer);
    sent.try_iter().collect()
}

/// A host, and what the page is sent through it.
fn heard(own: &Fixture) -> (Handle, std::sync::mpsc::Receiver<Value>) {
    let (send, sent) = std::sync::mpsc::channel();
    let host = Handle::new(
        "env",
        &own.root,
        Data::Nil,
        Arc::new(move |event| {
            if let moonframe_providers::Event::Sent { msg, .. } = event {
                let _ = send.send(moonframe_providers::to_json(&msg));
            }
        }),
    );
    (host, sent)
}

#[test]
fn only_the_users_own_cancel_is_silent() {
    let mut own = Fixture::new("answers");
    let mut ask = setup();
    ask["request"] = json!(7);
    let told = told_after(&mut own, ask.clone(), Answer::Cancelled);
    assert_eq!(told, [json!({"cancelled":true,"request":7})]);
    let told = told_after(&mut own, ask, Answer::Unanswered);
    assert_eq!(told[0]["request"], 7);
    assert!(
        told[0]["error"]
            .as_str()
            .unwrap()
            .contains("without an answer")
    );
    assert!(own.env.vars.is_empty());
}

#[test]
fn every_agent_a_key_is_given_to_has_a_line_of_its_own() {
    let named = |agents: Value| {
        let mut own = Fixture::new("names");
        let mut ask = setup();
        ask["save"]["scope"]["agents"] = agents;
        let question = native(&mut own, ask, Answer::Cancelled);
        let Body::Key(fields) = &question.body else {
            panic!("not a key: {:?}", question.body);
        };
        fields
            .iter()
            .find(|field| field.label == "Agents")
            .unwrap()
            .values
            .clone()
    };
    assert_eq!(named(json!(["claude", "codex"])), ["claude", "codex"]);
    assert_eq!(named(json!(["claude, codex"])), ["claude, codex"]);
}

fn request(own: &Fixture, told: &str, commit: &str) -> (std::path::PathBuf, String) {
    let token = told
        .split_once("MOONFRAME_GPG_TOKEN=")
        .unwrap()
        .1
        .split_once(' ')
        .unwrap()
        .0;
    let key = own.env.vars[0].gpg.as_ref().unwrap();
    let request = json!({"token":token, "fingerprint":key.fingerprint, "sign_commit":STANDARD.encode(commit)});
    (agents::address(&own.root, None), request.to_string())
}

fn serve<T: Send + 'static>(
    own: &mut Fixture,
    answer: Answer,
    task: impl FnOnce() -> T + Send + 'static,
) -> T {
    let task = thread::spawn(task);
    while !task.is_finished() {
        own.env.answer_agents();
        let snapshot = own.env.snapshot();
        if let Some(id) = snapshot["pending_commit"].as_u64() {
            assert!(!snapshot.to_string().contains("committer Dev"));
            let prompt = native(own, json!({"review_commit":id}), answer);
            let Body::Commit { rows, .. } = &prompt.body else {
                panic!("not a commit: {:?}", prompt.body);
            };
            let shown = rows.concat();
            for part in ["committer Dev", "SHA-256", "Changed files"] {
                assert!(shown.contains(part), "{part}");
            }
            assert!(own.env.snapshot().get("pending_commit").is_none());
        }
        thread::sleep(Duration::from_millis(5));
    }
    task.join().unwrap()
}

fn ask(own: &mut Fixture) -> String {
    let path = agents::address(&own.root, None);
    serve(own, Answer::Cancelled, move || {
        let call = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"gpg_key","arguments":{}}});
        let mut output = Vec::new();
        agents::serve(&path, format!("{call}\n").as_bytes(), &mut output).unwrap();
        let reply: Value = serde_json::from_slice(&output).unwrap();
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    })
}

fn sign(own: &mut Fixture, told: &str, commit: &str) -> Value {
    submit(own, told, commit, Answer::Approved)
}

fn submit(own: &mut Fixture, told: &str, commit: &str, answer: Answer) -> Value {
    let (path, request) = request(own, told, commit);
    serve(own, answer, move || {
        serde_json::from_str(&socket::ask(&path, &request).unwrap()).unwrap()
    })
}

#[test]
fn losing_the_chat_during_keyring_access_prevents_signing() {
    let _serial = super::CHAT_TEST.lock().unwrap();
    let mut own = Fixture::new("unlock");
    std::fs::create_dir_all(&own.root).unwrap();
    let host = Handle::new("env", &own.root, Data::Nil, Arc::new(|_| {}));
    own.env.listen(Listens::start(&host).unwrap());
    offer_chats(|| vec![chat("codex")]);
    create(&mut own);
    let command = ask(&mut own);
    own.record.disconnect_on_unlock();
    let reply = sign(&mut own, &command, COMMIT);
    assert!(reply["error"].as_str().unwrap().contains("active chat"));
    assert!(reply.get("text").is_none());
}

#[test]
fn a_chat_can_sign_one_commit_and_loses_access_when_scope_changes() {
    let _serial = super::CHAT_TEST.lock().unwrap();
    let mut own = Fixture::new("commit");
    std::fs::create_dir_all(&own.root).unwrap();
    let host = Handle::new("env", &own.root, Data::Nil, Arc::new(|_| {}));
    own.env.listen(Listens::start(&host).unwrap());
    offer_chats(|| vec![chat("codex")]);
    assert!(ask(&mut own).contains("No agent signing key"));
    assert!(own.record.privates().is_empty());
    let id = create(&mut own);
    let key = own.env.vars[0].gpg.clone().unwrap();
    for birth in [None, Some(1)] {
        offer_chats(move || {
            vec![crate::Chat {
                signing_birth: birth,
                ..chat("codex")
            }]
        });
        assert!(ask(&mut own).contains("new active chat"));
    }
    offer_chats(|| vec![chat("codex")]);
    // A chat root in a different process tree cannot authorize this caller.
    let mut other = Command::new("sleep").arg("30").spawn().unwrap();
    let pid = other.id();
    offer_chats(move || {
        vec![crate::Chat {
            pid,
            signing_birth: crate::signing_birth(pid),
            ..chat("codex")
        }]
    });
    let outside = ask(&mut own);
    other.kill().unwrap();
    other.wait().unwrap();
    assert!(outside.contains("Only a chat this app started"));
    offer_chats(|| vec![chat("codex")]);
    let declined = ask(&mut own);
    assert!(
        submit(&mut own, &declined, COMMIT, Answer::Cancelled)["error"]
            .as_str()
            .unwrap()
            .contains("declined")
    );
    assert!(sign(&mut own, &declined, COMMIT)["error"].is_string());
    for bad in [
        "hello",
        &COMMIT.replace("\n\n", "\nencoding A\nencoding B\n\n"),
        &COMMIT.replace("\n\n", "\nencoding invalid name\n\n"),
        "object abc\ntype commit\ntag v1\n\ntag",
        &COMMIT.replace(EMAIL, "other@example.com"),
        &COMMIT.replace("tree ", "tree bad "),
        &COMMIT.replace("\n\n", "\ngpgsig forged\n\n"),
    ] {
        let told = ask(&mut own);
        assert!(sign(&mut own, &told, bad)["error"].is_string());
    }
    let told = ask(&mut own);
    own.env.expire_grants();
    assert!(sign(&mut own, &told, COMMIT)["error"].is_string());
    let told = ask(&mut own);
    // A different chat cannot spend this grant, even with the token.
    offer_chats(|| vec![chat("claude")]);
    assert!(sign(&mut own, &told, COMMIT)["error"].is_string());
    offer_chats(|| vec![chat("codex")]);
    let result = sign(&mut own, &told, COMMIT);
    let text = result["text"]
        .as_str()
        .unwrap_or_else(|| panic!("{result}"));
    let (status, _) = crate::gpg::verify(text, &key.fingerprint, COMMIT.as_bytes()).unwrap();
    assert!(status.ends_with(&key.fingerprint));
    assert!(crate::gpg::verify(text, &key.fingerprint, b"changed").is_err());
    assert!(crate::gpg::verify(text, "wrong", COMMIT.as_bytes()).is_err());
    assert!(
        crate::gpg::verify(
            "[GNUPG:] SIG_CREATED\ninvalid",
            &key.fingerprint,
            COMMIT.as_bytes()
        )
        .is_err()
    );
    assert!(sign(&mut own, &told, COMMIT)["error"].is_string());
    if let Some(exe) = std::env::var_os("MOONFRAME_TEST_GPG") {
        real_git(&mut own, Path::new(&exe), &key.public);
    }
    let told = ask(&mut own);
    native(
        &mut own,
        json!({"save":{"id":id,"name":"AGENT_GPG_KEY","scope":{"kind":"agents","agents":["claude"]}}}),
        Answer::Approved,
    );
    assert!(sign(&mut own, &told, COMMIT)["error"].is_string());
    assert!(ask(&mut own).contains("No agent signing key"));
    offer_chats(Vec::new);
}

// MOONFRAME_TEST_GPG=/absolute/path/to/moonframe, with the env feature.
fn real_git(own: &mut Fixture, exe: &Path, public: &str) {
    let id = own.env.vars[0].id;
    native(own, json!({"export_revocation":id}), Answer::Approved);
    std::fs::write(own.root.join("revoked.asc"), copied().unwrap()).unwrap();
    std::fs::write(own.root.join("public.asc"), public).unwrap();
    for encoded in [false, true] {
        let command = ask(own).lines().nth(1).unwrap().replace(
            &crate::ssh::quoted(&std::env::current_exe().unwrap()),
            &crate::ssh::quoted(exe),
        );
        let root = own.root.clone();
        serve(own, Answer::Approved, move || {
            let script = if encoded {
                let command =
                    command.replace(" commit -S", " -c i18n.commitEncoding=ISO-8859-1 commit -S");
                format!(
                    "set -e\n{command} --allow-empty -m \"$(printf 'caf\\351')\"\ngit cat-file commit HEAD | grep '^encoding ISO-8859-1$'\ngit verify-commit HEAD\ngpg --batch --no-autostart --import revoked.asc\ngpg --batch --no-autostart --with-colons --list-keys | grep '^pub:r:'"
                )
            } else {
                format!(
                    "set -e\ngit init -q\n{command} --allow-empty -m signed\ngpg --batch --no-autostart --import public.asc\ngit verify-commit HEAD"
                )
            };
            let out = Command::new("sh")
                .args(["-c", &script])
                .current_dir(&root)
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap())
                .env("HOME", &root)
                .env("GNUPGHOME", &root)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "Dev")
                .env("GIT_AUTHOR_EMAIL", EMAIL)
                .env("GIT_COMMITTER_NAME", "Dev")
                .env("GIT_COMMITTER_EMAIL", EMAIL)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        });
    }
}
