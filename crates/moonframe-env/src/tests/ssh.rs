//! The SSH keys made for agents. They run the system's `ssh-keygen`.
use {
    crate::{
        Scope, SshKey, Var,
        agents::Asked,
        closest,
        provider::{Env, Keep},
        ssh,
    },
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    },
};

/// A provider whose keys go to a folder of the test's own.
struct Fixture {
    env: Env,
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        Self::kept(name, None)
    }

    fn kept(name: &str, keep: Option<Box<dyn Keep>>) -> Self {
        let root =
            std::env::temp_dir().join(format!("moonframe-ssh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut env = Env::new(keep);
        env.keys = Some(root.join("ssh"));
        Self { env, root }
    }

    /// What `agent` hears as it asks, having logged in to `hosts`.
    fn ask(&mut self, agent: &str, hosts: &[&str]) -> Result<String, String> {
        self.env.key_for(&Asked {
            agent: agent.to_owned(),
            cwd: std::env::temp_dir(),
            hosts: json!(hosts),
        })
    }

    fn save(&mut self, save: Value) -> Value {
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

fn key(var: &Var) -> &SshKey {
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
    assert_eq!((own.env.vars.len(), own.files()), (1, 2));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }
    // Neither agents nor mods are given the private half itself.
    let shown = own.env.snapshot().to_string();
    for line in std::fs::read_to_string(&path).unwrap().lines() {
        assert!(!shown.contains(line) && !told.contains(line));
    }
    // It comes back as it was, and goes with its variable.
    assert_eq!(Var::from_kept(&var.to_kept()).unwrap().ssh, var.ssh);
    own.env.manage(&json!({ "delete": var.id }));
    assert_eq!(own.files(), 0);
}

#[test]
fn hosts_that_worked_are_noted_once_and_only_as_hosts() {
    let mut own = Fixture::new("hosts");
    own.ask("claude", &["me@web1"]).unwrap();
    let told = own.ask("claude", &["me@web1", "db", "::1"]).unwrap();
    assert!(told.contains("me@web1, db, ::1"));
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
    assert_eq!(key(&own.env.vars[0]).hosts, ["me@web1", "db", "::1"]);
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
    assert!(key(&own.env.vars[0]).hosts.is_empty());
    assert_eq!(own.env.vars.len(), 1);

    let told = |vars: &[Var], agent: &str| {
        let same = |path: &Path| Some(path.to_owned());
        ssh::words(&ssh::keys(&closest(vars, None, Some(agent), None, &same)))
    };
    let path = own.env.vars[0].value.expose_secret().to_owned();
    assert!(told(&own.env.vars, "codex").unwrap().contains(&path));
    assert_eq!(told(&own.env.vars, "claude"), None);
    // One whose file is gone would only fail.
    std::fs::remove_file(&path).unwrap();
    assert_eq!(told(&own.env.vars, "codex"), None);
    assert!(own.ask("codex", &[]).unwrap_err().contains("gone"));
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
    assert_eq!(own.files(), 2);
}

#[test]
fn the_tool_names_what_its_list_holds() {
    let bare = moonframe_providers::mcp::bare_lists(&crate::agents::tools());
    assert!(bare.is_empty(), "{bare:?}");
}

/// A keyring that refuses what it is given while it is set.
struct Refuses(Arc<AtomicBool>);

impl Keep for Refuses {
    fn load(&self) -> Result<Option<SecretString>, String> {
        Ok(None)
    }

    fn save(&self, _: &SecretString) -> Result<(), String> {
        if self.0.load(Ordering::Relaxed) {
            return Err("the keyring refused".to_owned());
        }
        Ok(())
    }
}

#[test]
fn a_key_that_cannot_be_saved_is_never_told_of_nor_left_behind() {
    let refuses = Arc::new(AtomicBool::new(true));
    let mut own = Fixture::kept("unsaved", Some(Box::new(Refuses(Arc::clone(&refuses)))));
    let refused = own.ask("claude", &["web1"]).unwrap_err();
    assert!(refused.contains("the keyring refused") && !refused.contains("ssh-ed25519"));
    assert_eq!((own.env.vars.len(), own.files()), (0, 0));
    // Nothing is left to save.
    assert!(own.env.snapshot().get("unsaved").is_none());
    refuses.store(false, Ordering::Relaxed);
    assert!(own.ask("claude", &["web1"]).is_ok());
    assert_eq!((own.env.vars.len(), own.files()), (1, 2));
}
