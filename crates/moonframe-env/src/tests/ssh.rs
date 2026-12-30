//! The SSH keys made for agents, as the user and agents see them.
use {
    crate::{
        SERVER, Scope, Shared, SshKey, Var, agents,
        chats::Chat,
        merge::merge,
        provider::{Env, Keep},
        ssh, words_of,
    },
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    },
};

/// A provider whose keys go to a folder of the test's own.
pub(super) struct Fixture {
    pub env: Env,
    pub root: PathBuf,
    /// What its keyring keeps, unless the test gave it another.
    pub record: Record,
}

impl Fixture {
    pub fn new(name: &str) -> Self {
        let record = Record::default();
        let mut own = Self::kept(name, Some(Box::new(record.clone())));
        own.record = record;
        own
    }

    pub(super) fn kept(name: &str, keep: Option<Box<dyn Keep>>) -> Self {
        let root =
            std::env::temp_dir().join(format!("moonframe-ssh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut env = Env::new(keep);
        env.keys = Some(root.join("ssh"));
        let record = Record::default();
        Self { env, root, record }
    }

    /// What `agent` hears as it asks, having logged in to `hosts`.
    pub fn ask(&mut self, agent: &str, hosts: &[&str]) -> Result<String, String> {
        self.env.key_for(&chat(agent), &json!(hosts), |_, _| {
            Ok(PathBuf::from("/run/key.sock"))
        })
    }

    pub fn save(&mut self, save: Value) -> Value {
        self.env.manage(&json!({ "save": save })).unwrap()
    }

    fn files(&self) -> usize {
        std::fs::read_dir(self.root.join("ssh")).map_or(0, Iterator::count)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(super) fn chat(agent: &str) -> Chat {
    Chat {
        pid: std::process::id(),
        signing_birth: crate::signing_birth(std::process::id()),
        agent: agent.to_owned(),
        folder: std::env::temp_dir().canonicalize().ok(),
    }
}

pub(super) fn key(var: &Var) -> &SshKey {
    var.ssh.as_ref().unwrap()
}

#[test]
fn the_first_to_ask_has_a_key_made_and_later_ones_are_told_of_it() {
    let mut own = Fixture::new("made");
    let told = own.ask("claude", &[]).unwrap();
    let var = own.env.vars[0].clone();
    let path = PathBuf::from(var.value.expose_secret());
    assert_eq!(var.name, "AGENT_SSH_KEY");
    assert!(key(&var).public.starts_with("ssh-ed25519 "));
    assert!(key(&var).public.contains(" agents-of-"));
    assert!(told.contains(&key(&var).public) && told.contains(&path.display().to_string()));
    assert_eq!(own.ask("codex", &[]).unwrap(), told);
    // Only the public half is a file.
    assert_eq!((own.env.vars.len(), own.files()), (1, 1));
    let file = std::fs::read_to_string(&path).unwrap();
    assert_eq!(file.trim_end(), key(&var).public);
    // The private one is in the keyring, and nowhere else.
    let private = own.record.privates();
    let [private] = &private[..] else {
        panic!("one private half");
    };
    let record = own.record.load().unwrap().unwrap();
    let given = crate::pair(&var).1;
    for seen in [
        &own.env.snapshot().to_string(),
        &told,
        &file,
        &given,
        record.expose_secret(),
    ] {
        assert!(!seen.contains(private.as_str()));
    }
    // It comes back as it was, and goes with its variable.
    assert_eq!(Var::from_kept(&var.to_kept()).unwrap().ssh, var.ssh);
    own.env.manage(&json!({ "delete": var.id }));
    assert_eq!(own.files(), 0);
    assert!(own.record.privates().is_empty());
}

/// Its row stays, to be deleted again, while the key could still log in.
#[test]
fn a_key_the_keyring_does_not_let_go_of_keeps_its_row() {
    let refuses = Arc::new(AtomicBool::new(false));
    let keep = Refuses(Record::default(), Arc::clone(&refuses));
    let mut own = Fixture::kept("undeleted", Some(Box::new(keep)));
    own.ask("claude", &[]).unwrap();
    let id = own.env.vars[0].id;
    refuses.store(true, Ordering::Relaxed);
    let answer = own.env.manage(&json!({ "delete": id })).unwrap();
    assert!(answer["error"].as_str().unwrap().contains("not deleted"));
    assert_eq!(own.env.vars.len(), 1);
    refuses.store(false, Ordering::Relaxed);
    assert_eq!(own.env.manage(&json!({ "delete": id })), None);
    assert!(own.env.vars.is_empty());
}

#[test]
fn a_host_an_agent_notes_waits_for_the_user_and_is_told_to_no_one() {
    let mut own = Fixture::new("hosts");
    let told = own.ask("claude", &["me@web1", "evil"]).unwrap();
    assert!(told.contains("Noted."));
    let later = own.ask("codex", &["me@web1"]).unwrap();
    assert!(!later.contains("Noted.") && !later.contains("evil") && !later.contains("me@web1"));
    let var = own.env.vars[0].clone();
    assert_eq!(key(&var).waiting, ["me@web1", "evil"]);
    assert!(key(&var).hosts.is_empty());
    assert_eq!(Var::from_kept(&var.to_kept()).unwrap().ssh, var.ssh);
    let words = |own: &Fixture| words_of(&own.env.vars, Some(&std::env::temp_dir()), "codex", true);
    assert!(!words(&own).unwrap().contains("me@web1"));

    let settle = |own: &mut Fixture, name: &str, keep: bool| {
        own.env
            .manage(&json!({ "host": { "id": var.id, "name": name, "keep": keep } }))
    };
    assert_eq!(settle(&mut own, "me@web1", true), None);
    assert_eq!(settle(&mut own, "evil", false), None);
    assert!(settle(&mut own, "never-noted", true).is_some());
    assert_eq!(key(&own.env.vars[0]).hosts, ["me@web1"]);
    assert!(key(&own.env.vars[0]).waiting.is_empty());
    assert!(words(&own).unwrap().contains("Known to work on: me@web1."));
    // One known already has nothing to confirm; one the user types neither.
    assert!(!own.ask("claude", &["me@web1"]).unwrap().contains("Noted."));
    own.ask("claude", &["db"]).unwrap();
    own.save(json!({ "id": var.id, "name": var.name, "scope": {}, "hosts": ["db"] }));
    assert_eq!(key(&own.env.vars[0]).hosts, ["db"]);
    assert!(key(&own.env.vars[0]).waiting.is_empty());
}

#[test]
fn only_a_list_of_hosts_is_taken() {
    let mut own = Fixture::new("list");
    for host in [
        "-oProxyCommand=evil",
        "me@-x",
        "web1; rm",
        "web1`x`",
        "web1\nAlso",
        "web1:2222",
    ] {
        assert!(own.ask("claude", &[host]).is_err(), "{host}");
    }
    for list in [json!("web1"), json!([42]), json!({ "a": 1 }), json!([null])] {
        assert!(ssh::hosts(&list).is_err(), "{list}");
    }
    assert_eq!(ssh::hosts(&Value::Null).unwrap(), Vec::<String>::new());
    assert_eq!(ssh::hosts(&json!(["a", " a ", "::1"])).unwrap(), [
        "a", "::1"
    ]);
    assert!(own.env.vars.is_empty());
}

/// An empty Luau table has no kind: the page's empty list comes as a map.
#[test]
fn the_user_can_clear_the_hosts() {
    let mut own = Fixture::new("clear");
    own.ask("claude", &[]).unwrap();
    let id = own.env.vars[0].id;
    for (hosts, left) in [(json!(["web1"]), 1), (json!({}), 0)] {
        let save = json!({ "id": id, "name": "AGENT_SSH_KEY", "scope": {}, "hosts": hosts });
        let answer = own.save(save);
        assert!(answer["saved"].is_u64(), "{answer}");
        assert_eq!(key(&own.env.vars[0]).hosts.len(), left);
    }
}

#[test]
fn a_key_the_user_gave_to_some_is_not_told_to_others_nor_made_twice() {
    let mut own = Fixture::new("some");
    own.ask("claude", &[]).unwrap();
    let id = own.env.vars[0].id;
    let scope = json!({ "kind": "agents", "agents": ["codex"] });
    own.save(json!({ "id": id, "name": "AGENT_SSH_KEY", "scope": scope }));
    assert!(own.ask("codex", &[]).is_ok());
    let refused = own.ask("claude", &["web1"]).unwrap_err();
    assert!(refused.contains("not for you"), "{refused}");
    assert!(key(&own.env.vars[0]).waiting.is_empty());
    assert_eq!(own.env.vars.len(), 1);

    // Its public half's file is only a copy; its private half is not.
    let path = own.env.vars[0].value.expose_secret().to_owned();
    std::fs::remove_file(&path).unwrap();
    assert!(own.ask("codex", &[]).is_ok());
    assert!(Path::new(&path).is_file());
    own.record.1.lock().unwrap().clear();
    assert!(own.ask("codex", &[]).unwrap_err().contains("no longer has"));
}

#[test]
fn a_change_keeps_the_key_and_a_variable_of_its_name_stays_the_users() {
    let mut own = Fixture::new("change");
    own.save(json!({ "name": "AGENT_SSH_KEY", "value": "/mine", "scope": {} }));
    own.ask("claude", &[]).unwrap();
    let before = own.env.vars[1].clone();
    assert_eq!(before.name, "AGENT_SSH_KEY_2");
    let scope = json!({ "kind": "agents", "agents": ["codex"] });
    own.save(json!({ "id": before.id, "name": "DEPLOY_KEY", "value": "/etc/passwd", "secret": true, "hosts": ["web1"], "scope": scope }));
    let after = &own.env.vars[1];
    assert_eq!(after.name, "DEPLOY_KEY");
    assert_eq!(after.scope, Scope::Agents(vec!["codex".to_owned()]));
    assert_eq!(key(after).hosts, ["web1"]);
    assert_eq!(after.value.expose_secret(), before.value.expose_secret());
    // Nor does an import write over it.
    own.save(json!({ "id": before.id, "name": "DEPLOY_KEY", "scope": {} }));
    let answer = own
        .env
        .manage(&json!({ "import": "DEPLOY_KEY=x" }))
        .unwrap();
    assert_eq!(answer["imported"], 0);
    assert_eq!(own.files(), 1);
}

#[test]
fn the_tool_names_what_its_list_holds() {
    let bare = moonframe_providers::mcp::bare_lists(&agents::tools());
    assert!(bare.is_empty(), "{bare:?}");
}

/// A keyring that refuses what it is given while it is set.
struct Refuses(Record, Arc<AtomicBool>);

impl Keep for Refuses {
    fn keyring(&self) -> bool {
        true
    }

    fn load(&self) -> Result<Option<SecretString>, String> {
        self.0.load()
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        if self.1.load(Ordering::Relaxed) {
            return Err("the keyring refused".to_owned());
        }
        self.0.save(record)
    }

    fn private(&self, name: &str) -> Result<Option<SecretString>, String> {
        self.0.private(name)
    }

    /// It still takes a new one: the record, saved next, is refused.
    fn set_private(&self, name: &str, private: Option<&SecretString>) -> Result<(), String> {
        if name == "agent gpg settings" && self.1.load(Ordering::Relaxed) {
            return Err("the keyring refused".into());
        }
        if private.is_none()
            && self.1.load(Ordering::Relaxed)
            && !self.0.0.lock().unwrap().is_none()
        {
            return Err("the keyring refused".to_owned());
        }
        self.0.set_private(name, private)
    }
}

#[test]
fn a_key_that_cannot_be_saved_is_never_told_of_nor_left_behind() {
    let refuses = Arc::new(AtomicBool::new(true));
    let record = Record::default();
    let keep = Refuses(record.clone(), Arc::clone(&refuses));
    let mut own = Fixture::kept("unsaved", Some(Box::new(keep)));
    assert!(
        own.save(json!({"gpg":"dev@example.com","scope":{},"acknowledge":true}))["error"]
            .is_string()
    );
    assert!(own.env.vars.is_empty() && record.privates().is_empty());
    let refused = own.ask("claude", &["web1"]).unwrap_err();
    assert!(refused.contains("the keyring refused") && !refused.contains("ssh-ed25519"));
    assert_eq!((own.env.vars.len(), own.files()), (0, 0));
    assert!(record.privates().is_empty());
    // Nothing is left to save.
    assert!(own.env.snapshot().get("unsaved").is_none());
    refuses.store(false, Ordering::Relaxed);
    assert!(own.ask("claude", &["web1"]).is_ok());
    assert_eq!((own.env.vars.len(), own.files()), (1, 1));
}

/// A build with no keyring: it refuses a key, as the app's own store does.
struct Plain(Record);

impl Keep for Plain {
    fn load(&self) -> Result<Option<SecretString>, String> {
        self.0.load()
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        self.0.save(record)
    }

    fn private(&self, name: &str) -> Result<Option<SecretString>, String> {
        self.0.private(name)
    }

    fn set_private(&self, _: &str, _: Option<&SecretString>) -> Result<(), String> {
        Err("this build has no keyring".to_owned())
    }

    fn in_file(&self) -> bool {
        true
    }
}

#[test]
fn a_build_with_no_keyring_makes_no_key_and_says_so() {
    let mut own = Fixture::kept("plain", Some(Box::new(Plain(Record::default()))));
    assert!(own.save(json!({"gpg":"me@example.com","scope":{}}))["error"].is_string());
    assert!(own.ask("claude", &[]).unwrap_err().contains("no keyring"));
    assert_eq!((own.env.vars.len(), own.files()), (0, 0));
    assert_eq!(own.env.snapshot()["in_file"], true);
    let kept = Fixture::new("in-keyring");
    assert!(kept.env.snapshot().get("in_file").is_none());
}

/// One record, as two profiles of an app share.
#[derive(Clone, Default)]
pub(super) struct Record(
    Arc<Mutex<Option<String>>>,
    Arc<Mutex<HashMap<String, String>>>,
    Arc<AtomicBool>,
);

impl Record {
    /// Model the chat closing while the keyring waits for an unlock.
    #[cfg(unix)]
    pub(super) fn disconnect_on_unlock(&self) {
        self.2.store(true, Ordering::SeqCst);
    }

    /// The private halves in it.
    pub(super) fn privates(&self) -> Vec<String> {
        self.1.lock().unwrap().values().cloned().collect()
    }
}

impl Keep for Record {
    fn keyring(&self) -> bool {
        true
    }

    fn load(&self) -> Result<Option<SecretString>, String> {
        Ok(self.0.lock().unwrap().clone().map(SecretString::from))
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(record.expose_secret().to_owned());
        Ok(())
    }

    fn private(&self, name: &str) -> Result<Option<SecretString>, String> {
        if name.starts_with("gpg ") && self.2.swap(false, Ordering::SeqCst) {
            crate::offer_chats(Vec::new);
        }
        let privates = self.1.lock().unwrap();
        Ok(privates.get(name).cloned().map(SecretString::from))
    }

    fn set_private(&self, name: &str, private: Option<&SecretString>) -> Result<(), String> {
        let mut privates = self.1.lock().unwrap();
        match private {
            Some(private) => privates.insert(name.to_owned(), private.expose_secret().to_owned()),
            None => privates.remove(name),
        };
        Ok(())
    }
}

/// A shared record slow to answer, so two that read it at once both do so
/// before either saves.
struct Slow(Record);

impl Keep for Slow {
    fn load(&self) -> Result<Option<SecretString>, String> {
        let kept = self.0.load();
        std::thread::sleep(std::time::Duration::from_millis(200));
        kept
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        self.0.save(record)
    }

    fn private(&self, name: &str) -> Result<Option<SecretString>, String> {
        self.0.private(name)
    }

    fn set_private(&self, name: &str, private: Option<&SecretString>) -> Result<(), String> {
        self.0.set_private(name, private)
    }
}

#[test]
fn two_profiles_that_ask_at_once_get_one_key() {
    let record = Record::default();
    let folder = Fixture::new("turns");
    let start = Arc::new(std::sync::Barrier::new(3));
    let asks = ["at-once-one", "at-once-two"].map(|name| {
        let mut own = Fixture::kept(name, Some(Box::new(Slow(record.clone()))));
        own.env.lock = Some(folder.root.join("env.lock"));
        let start = Arc::clone(&start);
        std::thread::spawn(move || {
            start.wait();
            let told = own.ask("claude", &[]).unwrap();
            // Kept until both are told: its key's file goes with it.
            (own, told)
        })
    });
    let mut third = Fixture::kept("at-once-three", Some(Box::new(Slow(record.clone()))));
    third.env.lock = Some(folder.root.join("env.lock"));
    start.wait();
    // A variable saved meanwhile drops no key, nor is it dropped.
    third.save(json!({ "name": "PLAIN", "value": "1", "scope": {} }));
    let [(one, told), (two, also)] = asks.map(|ask| ask.join().unwrap());
    assert_eq!(told, also);
    assert_eq!(one.files() + two.files(), 1);
    third.env.load();
    let kept = &third.env.vars;
    assert_eq!(kept.iter().filter(|var| var.ssh.is_some()).count(), 1);
    assert!(kept.iter().any(|var| var.name == "PLAIN"));
}

#[test]
fn two_profiles_that_share_a_record_share_its_key() {
    let record = Record::default();
    let mut one = Fixture::kept("one", Some(Box::new(record.clone())));
    let mut two = Fixture::kept("two", Some(Box::new(record.clone())));
    one.env.load();
    two.env.load();
    let told = one.ask("claude", &[]).unwrap();
    assert_eq!(two.ask("claude", &[]).unwrap(), told);
    assert_eq!(two.files(), 0);
    // Nor does a variable set in one drop what the other made since.
    let mut three = Fixture::kept("three", Some(Box::new(record.clone())));
    three.env.load();
    one.save(json!({ "name": "ONE", "value": "1", "scope": {} }));
    three.save(json!({ "name": "THREE", "value": "3", "scope": {} }));
    two.env.manage(&json!({ "delete": 999 }));
    let names: Vec<&str> = two.env.vars.iter().map(|var| var.name.as_str()).collect();
    assert_eq!(names, ["AGENT_SSH_KEY", "ONE", "THREE"]);
}

#[test]
fn each_app_answers_its_own_agents() {
    let provider = Path::new("/app/providers/env");
    let at = |files: Option<&str>| agents::address(provider, files.map(Path::new));
    assert_eq!(at(Some("/a")), at(Some("/a")));
    assert_ne!(at(Some("/a")), at(Some("/b")));
    assert_ne!(at(Some("/a")), at(None));
}

#[test]
fn a_noted_host_leaves_a_chat_started_ahead_good() {
    let mut own = Fixture::new("ahead");
    let mut shared = Shared {
        vars: Arc::from(Vec::new()),
        generation: 0,
        owner: 0,
        pending: true,
    };
    // The first read counts, even of none.
    shared.share(1, &[]);
    assert_eq!(shared.generation, 1);
    own.ask("claude", &[]).unwrap();
    shared.share(1, &own.env.vars);
    assert_eq!(shared.generation, 2);
    own.ask("claude", &["web1"]).unwrap();
    shared.share(1, &own.env.vars);
    assert_eq!(shared.generation, 2);
    assert_eq!(key(&shared.vars[0]).waiting, ["web1"]);
    own.save(json!({ "id": own.env.vars[0].id, "name": "OTHER", "scope": {} }));
    shared.share(1, &own.env.vars);
    assert_eq!(shared.generation, 3);
}

#[test]
fn a_new_chat_hears_of_the_tool_only_where_it_may_have_it() {
    let mut own = Fixture::new("words");
    let words =
        |own: &Fixture, asks| words_of(&own.env.vars, Some(&std::env::temp_dir()), "codex", asks);
    assert!(words(&own, true).unwrap().contains(SERVER));
    assert_eq!(words(&own, false), None);
    own.ask("claude", &[]).unwrap();
    assert!(words(&own, true).unwrap().contains("AGENT_SSH_KEY"));
    assert_eq!(words(&own, false), None);
    // Nothing of a key given only to others.
    let scope = json!({ "kind": "agents", "agents": ["claude"] });
    own.save(json!({ "id": own.env.vars[0].id, "name": "AGENT_SSH_KEY", "scope": scope }));
    assert_eq!(words(&own, true), None);
}

/// A shared record one profile can't save to for a while.
struct Stuck(Record, Arc<AtomicBool>);

impl Keep for Stuck {
    fn load(&self) -> Result<Option<SecretString>, String> {
        self.0.load()
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        if self.1.load(Ordering::Relaxed) {
            return Err("the keyring refused".to_owned());
        }
        self.0.save(record)
    }

    fn private(&self, name: &str) -> Result<Option<SecretString>, String> {
        self.0.private(name)
    }

    fn set_private(&self, name: &str, private: Option<&SecretString>) -> Result<(), String> {
        self.0.set_private(name, private)
    }
}

#[test]
fn a_change_saved_late_keeps_what_another_profile_saved_meanwhile() {
    let (record, stuck) = (Record::default(), Arc::new(AtomicBool::new(false)));
    let keep = Stuck(record.clone(), Arc::clone(&stuck));
    let mut late = Fixture::kept("late", Some(Box::new(keep)));
    let mut other = Fixture::kept("other", Some(Box::new(record.clone())));
    let plain = |name: &str, value: &str| json!({ "name": name, "value": value, "scope": {} });
    let edited = late.save(plain("EDITED", "1"))["saved"].clone();
    let gone = late.save(plain("GONE", "1"))["saved"].clone();
    late.save(plain("SAME", "1"));

    stuck.store(true, Ordering::Relaxed);
    late.save(json!({ "id": edited, "name": "EDITED", "value": "2", "scope": {} }));
    late.env.manage(&json!({ "delete": gone }));
    late.save(plain("LATE", "1"));
    assert!(late.env.snapshot()["unsaved"].is_string());

    let told = other.ask("claude", &["web1"]).unwrap();
    let same = other
        .env
        .vars
        .iter()
        .find(|var| var.name == "SAME")
        .unwrap();
    let same = same.id;
    other.save(json!({ "id": same, "name": "SAME", "value": "3", "scope": {} }));

    stuck.store(false, Ordering::Relaxed);
    late.env.manage(&json!({ "retry": true }));
    assert!(late.env.snapshot().get("unsaved").is_none());
    other.env.load();
    let mut kept: Vec<(&str, &str)> = other
        .env
        .vars
        .iter()
        .filter(|var| var.ssh.is_none())
        .map(|var| (var.name.as_str(), var.value.expose_secret()))
        .collect();
    kept.sort_unstable();
    assert_eq!(kept, [("EDITED", "2"), ("LATE", "1"), ("SAME", "3")]);
    // The key is still the one its agent was told of, with its host.
    let (_, public) = told.split_once("ssh-ed25519 ").unwrap();
    let public = public.split_whitespace().next().unwrap();
    let made = late.env.vars.iter().find(|var| var.ssh.is_some()).unwrap();
    assert!(key(made).public.contains(public));
    assert_eq!(key(made).waiting, ["web1"]);
    let mut ids: Vec<u64> = late.env.vars.iter().map(|var| var.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), late.env.vars.len());
}

#[test]
fn hosts_changed_on_both_sides_are_joined_and_a_deleted_key_stays_so() {
    let var = |hosts: &[&str], waiting: &[&str]| {
        let own = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        Var {
            id: 1,
            name: "AGENT_SSH_KEY".to_owned(),
            value: SecretString::from("/keys/agent"),
            secret: false,
            scope: Scope::Everywhere,
            gpg: None,
            ssh: Some(SshKey {
                public: "ssh-ed25519 A".to_owned(),
                hosts: own(hosts),
                waiting: own(waiting),
                within: None,
            }),
        }
    };
    let base = [var(&["old"], &["web1", "evil"])];
    let ours = vec![var(&["old", "web1"], &["evil"])];
    let theirs = vec![var(&[], &["web1", "db"])];
    let merged = merge(&base, ours.clone(), theirs);
    assert_eq!(key(&merged[0]).hosts, ["web1"]);
    assert_eq!(key(&merged[0]).waiting, ["db"]);
    assert!(merge(&base, ours, Vec::new()).is_empty());
}

#[test]
fn a_host_noted_late_never_widens_a_key_limited_meanwhile() {
    let (record, stuck) = (Record::default(), Arc::new(AtomicBool::new(false)));
    let keep = Stuck(record.clone(), Arc::clone(&stuck));
    let mut late = Fixture::kept("late-host", Some(Box::new(keep)));
    let mut other = Fixture::kept("limits", Some(Box::new(record)));
    late.ask("claude", &[]).unwrap();
    stuck.store(true, Ordering::Relaxed);
    late.ask("claude", &["web1"]).unwrap();
    assert!(late.env.snapshot()["unsaved"].is_string());

    other.env.load();
    let (id, name) = (other.env.vars[0].id, other.env.vars[0].name.clone());
    let codex = json!({ "kind": "agents", "agents": ["codex"] });
    other.save(json!({ "id": id, "name": name, "scope": codex }));

    stuck.store(false, Ordering::Relaxed);
    late.env.manage(&json!({ "retry": true }));
    other.env.load();
    let [var] = &other.env.vars[..] else {
        panic!("one key");
    };
    assert_eq!(var.scope, Scope::Agents(vec!["codex".to_owned()]));
    assert_eq!(key(var).waiting, ["web1"]);
    assert!(late.ask("claude", &[]).is_err());
}

#[test]
fn only_what_was_changed_here_is_put_over_the_others_change() {
    let var = |value: &str, secret: bool, scope: Scope| Var {
        id: 1,
        name: "TOKEN".to_owned(),
        value: SecretString::from(value),
        secret,
        scope,
        gpg: None,
        ssh: None,
    };
    let folder = || Scope::Folder("~/code".to_owned());
    let joined = |ours: Var, theirs: Var| {
        let base = [var("old", true, Scope::Everywhere)];
        let merged = merge(&base, vec![ours], vec![theirs]).remove(0);
        let value = merged.value.expose_secret().to_owned();
        (value, merged.secret, merged.scope)
    };
    let theirs = || var("new", true, Scope::Everywhere);
    assert_eq!(
        joined(var("old", true, folder()), theirs()),
        ("new".to_owned(), true, folder())
    );
    // Made plain here: the secret typed there is not what is shown.
    assert_eq!(
        joined(var("old", false, Scope::Everywhere), theirs()),
        ("old".to_owned(), false, Scope::Everywhere)
    );
    // Made plain there: a secret typed here is still one.
    assert_eq!(
        joined(
            var("new", true, Scope::Everywhere),
            var("old", false, Scope::Everywhere)
        ),
        ("new".to_owned(), true, Scope::Everywhere)
    );
    // Made secret there: what is typed here is one too.
    let merged = merge(
        &[var("old", false, Scope::Everywhere)],
        vec![var("new", false, Scope::Everywhere)],
        vec![var("old", true, Scope::Everywhere)],
    );
    assert_eq!(merged[0].value.expose_secret(), "new");
    assert!(merged[0].secret);
}

#[test]
fn a_name_taken_on_both_sides_loses_neither_value() {
    let var = |id: u64, name: &str, value: &str| Var {
        id,
        name: name.to_owned(),
        value: SecretString::from(value),
        secret: true,
        scope: Scope::Everywhere,
        gpg: None,
        ssh: None,
    };
    let named = |vars: &[Var]| -> Vec<(String, String)> {
        let pair = |var: &Var| (var.name.clone(), var.value.expose_secret().to_owned());
        vars.iter().map(pair).collect()
    };
    let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    // Each renamed one of its own to the same name.
    let base = [var(1, "A", "a"), var(2, "B", "b")];
    let ours = vec![var(1, "SHARED", "a"), var(2, "B", "b")];
    let theirs = vec![var(1, "A", "a"), var(2, "SHARED", "b")];
    let merged = merge(&base, ours, theirs);
    assert_eq!(named(&merged), [pair("SHARED_2", "a"), pair("SHARED", "b")]);
    // Each added one of that name; the same one twice is one.
    let theirs = || vec![var(3, "NEW", "x")];
    let merged = merge(&[], vec![var(4, "NEW", "y")], theirs());
    assert_eq!(named(&merged), [pair("NEW", "x"), pair("NEW_2", "y")]);
    assert_eq!(merge(&[], vec![var(4, "NEW", "x")], theirs()).len(), 1);
    // The longest name still leaves room.
    let long = "N".repeat(128);
    let merged = merge(&[], vec![var(4, &long, "y")], vec![var(3, &long, "x")]);
    assert!(merged[1].name.len() <= 128 && merged[1].name != long);
}

#[test]
fn joined_hosts_past_the_most_one_may_add_are_read_back() {
    let names = |count: usize| -> Vec<String> { (0..count).map(|at| format!("h{at}")).collect() };
    let mut key = SshKey {
        public: "ssh-ed25519 A".to_owned(),
        hosts: names(51),
        waiting: names(52),
        within: None,
    };
    assert_eq!(SshKey::from_json(&key.to_json()), Some(key.clone()));
    assert!(!key.note(vec!["h1".to_owned()]).unwrap());
    assert!(key.note(vec!["new".to_owned()]).is_err());
    assert_eq!(key.waiting.len(), 52);
    // One that is no host is left out, and takes no other with it.
    let mut kept = key.to_json();
    kept["hosts"] = json!(["web1", "-oProxyCommand=x"]);
    assert_eq!(SshKey::from_json(&kept).unwrap().hosts, ["web1"]);
}

#[test]
fn a_variable_keeps_its_id_as_another_profiles_changes_come_in() {
    let (record, stuck) = (Record::default(), Arc::new(AtomicBool::new(true)));
    let keep = Stuck(record.clone(), Arc::clone(&stuck));
    let mut late = Fixture::kept("late-id", Some(Box::new(keep)));
    let mut other = Fixture::kept("other-id", Some(Box::new(record)));
    let plain = |name: &str| json!({ "name": name, "value": "1", "scope": {} });
    let own = late.save(plain("OWN"))["saved"].clone();
    let theirs = other.save(plain("THEIRS"))["saved"].clone();
    assert_ne!(own, theirs);
    // A Luau number holds either as it is.
    for id in [&own, &theirs] {
        assert!(id.as_u64().unwrap() < 1 << 53);
    }
    stuck.store(false, Ordering::Relaxed);
    // Asked with the id the page was given before the two were joined.
    late.env.manage(&json!({ "delete": own }));
    other.env.load();
    let names: Vec<&str> = other.env.vars.iter().map(|var| var.name.as_str()).collect();
    assert_eq!(names, ["THEIRS"]);
}

// Elsewhere the provider refuses, and the page shows no such button.
#[cfg(unix)]
#[test]
fn the_user_makes_the_ssh_key_before_any_agent_asks_and_only_one() {
    let mut own = Fixture::new("by-hand");
    let made = own.env.manage(&json!({"make_ssh": true})).unwrap();
    assert!(made["saved"].is_u64(), "{made}");
    assert_eq!((own.env.vars.len(), own.files()), (1, 1));
    let again = own.env.manage(&json!({"make_ssh": true})).unwrap();
    assert!(again["error"].is_string());
    assert_eq!(own.env.vars.len(), 1);
}
