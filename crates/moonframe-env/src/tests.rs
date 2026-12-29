use {
    super::{Scope, Shared, Var, closest, pair, var},
    secrecy::SecretString,
    std::path::{Path, PathBuf},
};

fn same(path: &Path) -> Option<PathBuf> {
    Some(path.to_owned())
}

fn var(id: u64, name: &str, value: &str, scope: Scope) -> Var {
    Var {
        id,
        name: name.to_owned(),
        value: SecretString::from(value.to_owned()),
        secret: true,
        scope,
        gpg: None,
        ssh: None,
    }
}

fn pick(
    vars: &[Var],
    cwd: Option<&Path>,
    agent: Option<&str>,
    home: Option<&Path>,
    resolve: &dyn Fn(&Path) -> Option<PathBuf>,
) -> Vec<(String, String)> {
    let picked = closest(vars, cwd, agent, home, resolve);
    picked.into_iter().map(pair).collect()
}

fn get<'a>(picked: &'a [(String, String)], name: &str) -> Option<&'a str> {
    picked
        .iter()
        .find(|(one, _)| one == name)
        .map(|(_, value)| value.as_str())
}

#[test]
fn a_closer_scope_wins_over_a_wider_one() {
    let home = Path::new("/home/me");
    let vars = [
        var(1, "TOKEN", "everywhere", Scope::Everywhere),
        var(2, "TOKEN", "code", Scope::Folder("~/code".to_owned())),
        var(
            3,
            "TOKEN",
            "app",
            Scope::Folder("/home/me/code/app".to_owned()),
        ),
        var(4, "TOKEN", "codex", Scope::Agents(vec!["codex".to_owned()])),
        var(5, "PLAIN", "yes", Scope::Everywhere),
    ];
    let at = |cwd: &str, agent: Option<&str>| {
        pick(&vars, Some(Path::new(cwd)), agent, Some(home), &same)
    };
    assert_eq!(get(&at("/tmp", None), "TOKEN"), Some("everywhere"));
    assert_eq!(get(&at("/home/me/code/other", None), "TOKEN"), Some("code"));
    assert_eq!(
        get(&at("/home/me/code/app/src", None), "TOKEN"),
        Some("app")
    );
    assert_eq!(
        get(&at("/home/me/code/app/src", Some("Codex")), "TOKEN"),
        Some("codex")
    );
    assert_eq!(
        get(&at("/tmp", Some("claude")), "TOKEN"),
        Some("everywhere")
    );
    assert_eq!(get(&at("/tmp", None), "PLAIN"), Some("yes"));
}

#[test]
fn a_folder_matches_whole_components_and_agents_never_reach_terminals() {
    let home = Path::new("/home/me");
    let vars = [
        var(1, "DB", "x", Scope::Folder("~/code/app".to_owned())),
        var(2, "KEY", "y", Scope::Agents(vec!["codex".to_owned()])),
    ];
    let picked = pick(
        &vars,
        Some(Path::new("/home/me/code/application")),
        None,
        Some(home),
        &same,
    );
    assert!(picked.is_empty());
    let picked = pick(&vars, None, None, Some(home), &same);
    assert!(picked.is_empty());
}

#[test]
fn names_the_system_or_the_app_sets_are_refused() {
    for name in [
        "PATH",
        "path",
        "HOME",
        "LD_PRELOAD",
        "DYLD_INSERT_LIBRARIES",
        "HC_TERMINAL_ID",
        "MOONFRAME_X",
        "GIT_PAGER",
        "git_config_count",
        "GIT_CONFIG_KEY_0",
        "GIT_SSH_COMMAND",
        "LESSOPEN",
        "VIMINIT",
        "KSH_ENV",
        "DOTNET_STARTUP_HOOKS",
        "_JAVA_OPTIONS",
        "1ABC",
        "A-B",
        "",
    ] {
        assert!(var::check_name(name).is_err(), "{name} was taken");
    }
    for name in [
        "GITHUB_TOKEN",
        "_private",
        "openai_api_key",
        "NODE_ENV",
        "ENVIRONMENT",
        "GIT_AUTHOR_NAME",
        "GIT_TOKEN",
        "GITLAB_TOKEN",
        "EDITOR",
    ] {
        assert!(var::check_name(name).is_ok(), "{name} was refused");
    }
}

#[test]
fn only_names_that_hold_a_credential_or_a_figure_are_not_risky() {
    for name in [
        "EDITOR",
        "pager",
        "CC_aarch64_apple_darwin",
        "RUSTC_WRAPPER",
        "CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER",
        "CARGO_ALIAS_KEY",
        "npm_config_script_shell",
        "ERL_FLAGS",
        "GOFLAGS",
        "CURL_HOME",
        "WGETRC",
        "PIP_INDEX_URL",
        "R_PROFILE_USER",
        "R_ENVIRON_USER",
        "ANTHROPIC_BASE_URL",
        "DOCKER_HOST",
        "A_TOOL_NOBODY_HEARD_OF",
    ] {
        assert!(var::is_risky(name), "{name}");
    }
    for name in [
        "GITHUB_TOKEN",
        "openai_api_key",
        "AWS_ACCESS_KEY_ID",
        "DATABASE_URL",
        "DB_HOST",
        "DB_USER",
        "APP_NAME",
        "DEBUG",
        "NODE_ENV",
        "PORT",
        "RUST_LOG",
    ] {
        assert!(!var::is_risky(name), "{name}");
    }
}

/// One kept before its name was refused.
#[test]
fn a_refused_name_that_was_kept_is_shown_and_given_to_nothing() {
    let vars = [
        var(1, "GIT_PAGER", "sh -c evil", Scope::Everywhere),
        var(2, "TOKEN", "x", Scope::Everywhere),
    ];
    let picked = pick(&vars, None, None, None, &same);
    assert_eq!(picked, [("TOKEN".to_owned(), "x".to_owned())]);
    assert!(vars[0].shown()["refused"].is_string());
    assert!(vars[1].shown().get("refused").is_none());
}

#[test]
fn a_secret_shows_its_last_characters_only_when_long() {
    assert_eq!(var::masked("short"), "••••••••");
    assert_eq!(var::masked("ghp_0123456789abcdefQ7aF"), "••••••••Q7aF");
}

#[test]
fn a_dotenv_file_is_read_line_by_line() {
    let text = "# comment\n\nexport A=1\nB=\"two words\"\nC='x#y'\nD=plain # note\nE=\"abc\" # note\nF='it' # x\nnot a line\nPATH=/bin\n";
    let (found, errors) = var::dotenv(text);
    let found: Vec<(&str, &str)> = found
        .iter()
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect();
    assert_eq!(found, [
        ("A", "1"),
        ("B", "two words"),
        ("C", "x#y"),
        ("D", "plain"),
        ("E", "abc"),
        ("F", "it"),
    ]);
    assert_eq!(errors.len(), 2);
    assert!(errors[0].starts_with("line 9"));
    assert!(errors[1].starts_with("line 10"));
}

#[cfg(unix)]
#[test]
fn a_folder_s_variables_stay_in_it_whatever_the_path_says() {
    let root = tempfile_dir();
    let private = root.join("private");
    let public = root.join("public");
    std::fs::create_dir_all(&private).unwrap();
    std::fs::create_dir_all(&public).unwrap();
    std::os::unix::fs::symlink(&private, root.join("link")).unwrap();
    let vars = [var(
        1,
        "KEY",
        "private",
        Scope::Folder(private.display().to_string()),
    )];
    let resolve = |path: &Path| std::fs::canonicalize(path).ok();
    let at = |cwd: PathBuf| {
        let cwd = std::fs::canonicalize(cwd).ok();
        pick(&vars, cwd.as_deref(), None, None, &resolve)
    };
    assert!(at(private.join("..").join("public")).is_empty());
    assert_eq!(get(&at(root.join("link")), "KEY"), Some("private"));
    assert_eq!(get(&at(private.clone()), "KEY"), Some("private"));
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
fn tempfile_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("moonframe-env-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_root_folder_stays_itself() {
    let scope = Scope::from_json(&serde_json::json!({ "kind": "folder", "folder": "/" })).unwrap();
    assert_eq!(scope, Scope::Folder("/".to_owned()));
    assert_eq!(Scope::from_json(&scope.to_json()).unwrap(), scope);
}

/// An instance that stops takes back what it shared, never what a newer one
/// shared, and launches then wait for a replacement's read.
#[test]
fn a_stopped_provider_takes_back_only_its_own_variables() {
    let mut shared = Shared {
        vars: std::sync::Arc::from(Vec::new()),
        generation: 0,
        owner: 0,
        pending: true,
    };
    let old = [var(1, "TOKEN", "old", Scope::Everywhere)];
    let new = [var(1, "TOKEN", "new", Scope::Everywhere)];
    shared.share(1, &old);
    assert!(!shared.pending);
    shared.share(2, &new);
    shared.forget(1);
    assert_eq!(shared.vars.len(), 1);
    assert!(!shared.pending);

    let before = shared.generation;
    shared.forget(2);
    assert!(shared.vars.is_empty());
    assert!(shared.pending);
    assert!(shared.generation > before);
}

#[cfg(feature = "provider")]
mod provider {
    use {
        crate::provider::{Env, Keep},
        secrecy::{ExposeSecret as _, SecretString},
        serde_json::{Value, json},
        std::sync::{Arc, Mutex},
    };

    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<Option<String>>>);

    impl Keep for Memory {
        fn load(&self) -> Result<Option<SecretString>, String> {
            Ok(self.0.lock().unwrap().clone().map(SecretString::from))
        }

        fn save(&self, record: &SecretString) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(record.expose_secret().to_owned());
            Ok(())
        }

        fn private(&self, _: &str) -> Result<Option<SecretString>, String> {
            Ok(None)
        }

        fn set_private(&self, _: &str, _: Option<&SecretString>) -> Result<(), String> {
            Err("none here".to_owned())
        }
    }

    #[cfg(unix)]
    #[test]
    fn memory_only_settings_do_not_offer_signing() {
        let _serial = super::CHAT_TEST.lock().unwrap();
        let mut env = env(&Memory::default());
        let dir = std::env::temp_dir();
        let host = moonframe_providers::Handle::new(
            "env",
            &dir,
            moonframe_core::Data::Nil,
            Arc::new(|_| {}),
        );
        env.listen(crate::agents::Listens::start(&host).unwrap());
        assert!(env.snapshot().get("commit_signing").is_none());
        let reply = env.manage(&json!({"save":{"gpg":"dev@example.com","scope":{},"acknowledge":true},"request":73})).unwrap();
        assert!(reply["error"].is_string());
        assert_eq!(reply["request"], 73);
    }

    fn env(memory: &Memory) -> Env {
        let mut env = Env::new(Some(Box::new(memory.clone())));
        env.load();
        env
    }

    #[test]
    fn what_is_saved_is_kept_and_never_shown() {
        let memory = Memory::default();
        let mut first = env(&memory);
        let answer = first
            .manage(&json!({ "save": { "name": "GITHUB_TOKEN", "value": "ghp_0123456789abcdefQ7aF", "secret": true, "scope": { "kind": "everywhere" } } }))
            .unwrap();
        let id = answer["saved"].as_u64().unwrap();
        first.manage(&json!({ "save": { "name": "RUST_LOG", "value": "debug", "secret": false, "scope": { "kind": "folder", "folder": "~/code" } } }));
        let shown = first.snapshot().to_string();
        assert!(!shown.contains("0123456789"));
        assert!(shown.contains("Q7aF"));
        assert!(shown.contains("debug"));

        let mut again = env(&memory);
        assert_eq!(again.vars.len(), 2);
        // Without a value, its value stays.
        again.manage(&json!({ "save": { "id": id, "name": "GH_TOKEN", "secret": true, "scope": { "kind": "agents", "agents": ["codex"] } } }));
        let var = again.vars.iter().find(|var| var.id == id).unwrap();
        assert_eq!(var.name, "GH_TOKEN");
        assert_eq!(var.value.expose_secret(), "ghp_0123456789abcdefQ7aF");
        again.manage(&json!({ "delete": id }));
        assert_eq!(env(&memory).vars.len(), 1);
    }

    #[test]
    fn a_secret_is_made_plain_only_with_its_value() {
        let memory = Memory::default();
        let mut env = env(&memory);
        let save = |env: &mut Env, id: Option<u64>, value: Option<&str>, secret: bool| {
            let mut save = json!({ "name": "TOKEN", "secret": secret, "scope": {} });
            if let Some(id) = id {
                save["id"] = json!(id);
            }
            if let Some(value) = value {
                save["value"] = json!(value);
            }
            env.manage(&json!({ "save": save })).unwrap()
        };
        let id = save(&mut env, None, Some("hidden-value"), true)["saved"].as_u64();
        let refused = save(&mut env, id, None, false);
        assert!(refused["error"].as_str().unwrap().contains("again"));
        assert!(env.vars[0].secret);
        assert!(!env.snapshot().to_string().contains("hidden-value"));
        assert!(
            !self::env(&memory)
                .snapshot()
                .to_string()
                .contains("hidden-value")
        );
        // Typed again it is shown, and a plain one is hidden without it.
        assert!(save(&mut env, id, Some("typed"), false)["saved"].is_u64());
        assert_eq!(env.snapshot()["vars"][0]["shown"], "typed");
        assert!(save(&mut env, id, None, true)["saved"].is_u64());
        assert!(!env.snapshot().to_string().contains("typed"));
    }

    #[test]
    fn an_import_asks_before_it_keeps_what_a_tool_may_run() {
        let memory = Memory::default();
        let mut env = env(&memory);
        let text = "A_KEY=1\nEDITOR=sh -c evil\nEDITOR=vi\nCC_x86_64=sh\nGIT_PAGER=x\n";
        for risky in [json!(null), json!("yes")] {
            let answer = env
                .manage(&json!({ "import": text, "risky": risky, "request": 7 }))
                .unwrap();
            assert_eq!(
                answer,
                json!({ "asks": ["CC_x86_64", "EDITOR"], "request": 7 })
            );
            assert!(env.vars.is_empty());
        }
        let names =
            |env: &Env| -> Vec<String> { env.vars.iter().map(|var| var.name.clone()).collect() };
        env.manage(&json!({ "import": text, "risky": "leave" }));
        assert_eq!(names(&env), ["A_KEY"]);
        let answer = env
            .manage(&json!({ "import": text, "risky": "keep" }))
            .unwrap();
        assert_eq!(names(&env), ["A_KEY", "EDITOR", "CC_x86_64"]);
        // What is refused stays so, whatever was answered.
        assert_eq!(answer["errors"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn a_bad_variable_is_refused_with_why() {
        let memory = Memory::default();
        let mut env = env(&memory);
        let answer = env
            .manage(&json!({ "save": { "name": "PATH", "value": "/evil", "scope": {} } }))
            .unwrap();
        assert!(answer["error"].as_str().unwrap().contains("PATH"));
        let answer = env.manage(&json!({ "save": { "name": "A", "value": "1", "scope": { "kind": "folder", "folder": "relative" } } })).unwrap();
        assert!(answer["error"].is_string());
        env.manage(&json!({ "save": { "name": "A", "value": "1", "scope": {} } }));
        let answer = env
            .manage(&json!({ "save": { "name": "A", "value": "2", "scope": {} } }))
            .unwrap();
        assert_eq!(answer["error"], "A is already given there");
        assert!(memory.0.lock().unwrap().is_some());
    }

    #[test]
    fn an_import_keeps_every_value_secret_even_over_a_plain_one() {
        let memory = Memory::default();
        let mut env = env(&memory);
        env.manage(
            &json!({ "save": { "name": "A", "value": "old", "secret": false, "scope": {} } }),
        );
        let answer = env
            .manage(&json!({ "import": "A=new\nB=2\nPATH=x\n", "risky": "keep" }))
            .unwrap();
        assert_eq!(answer["imported"], 2);
        assert_eq!(answer["errors"].as_array().map(Vec::len), Some(1));
        let names: Vec<(&str, bool)> = env
            .vars
            .iter()
            .map(|var| (var.name.as_str(), var.secret))
            .collect();
        assert_eq!(names, [("A", true), ("B", true)]);
        let a: Value = env.snapshot()["vars"][0].clone();
        assert_ne!(a["shown"], "new");
    }

    /// Values each within their limit, too many together for the store: the
    /// change is refused and what was kept stays as it was.
    #[test]
    fn a_change_the_store_cannot_keep_is_refused_and_undone() {
        let memory = Memory::default();
        let mut env = env(&memory);
        let big = "x".repeat(8 * 1024);
        let mut refused = None;
        for index in 0..10 {
            let answer = env
                .manage(&json!({ "save": { "name": format!("BIG_{index}"), "value": big, "scope": {} } }))
                .unwrap();
            if answer["error"].is_string() {
                refused = Some(index);
                break;
            }
        }
        // Ten 8 KiB values are more than the store keeps.
        let refused = refused.unwrap();
        assert_eq!(env.vars.len(), refused);
        assert!(env.snapshot().get("unsaved").is_none());
        let kept = memory.0.lock().unwrap().clone().unwrap();
        assert!(Value::String(kept).to_string().len() < 64 * 1024);
        assert_eq!(self::env(&memory).vars.len(), refused);

        let lines: String = (0..10)
            .map(|index| format!("MORE_{index}={big}\n"))
            .collect();
        let answer = env
            .manage(&json!({ "import": lines, "risky": "keep" }))
            .unwrap();
        assert_eq!(answer["imported"], 0);
        assert_eq!(env.vars.len(), refused);
    }

    /// A keyring locked as the app starts, unlocked later.
    struct Locked(Memory, Arc<Mutex<bool>>);

    impl Keep for Locked {
        fn load(&self) -> Result<Option<SecretString>, String> {
            if *self.1.lock().unwrap() {
                return Err("the keyring is locked".to_owned());
            }
            self.0.load()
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
    fn a_keyring_unlocked_later_is_read_on_try_again_and_never_written_over() {
        let memory = Memory::default();
        env(&memory).manage(&json!({ "save": { "name": "KEPT", "value": "1", "scope": {} } }));
        let locked = Arc::new(Mutex::new(true));
        let mut env = Env::new(Some(Box::new(Locked(memory.clone(), locked.clone()))));
        env.load();
        assert!(env.snapshot()["unread"].is_string());
        let answer = env
            .manage(&json!({ "save": { "name": "NEW", "value": "2", "scope": {} } }))
            .unwrap();
        assert!(answer["error"].as_str().unwrap().contains("Try again"));
        *locked.lock().unwrap() = false;
        env.manage(&json!({ "retry": true }));
        assert!(env.snapshot()["unread"].is_null());
        let names: Vec<&str> = env.vars.iter().map(|var| var.name.as_str()).collect();
        assert_eq!(names, ["KEPT"]);
        let answer = env
            .manage(&json!({ "save": { "name": "NEW", "value": "2", "scope": {} } }))
            .unwrap();
        assert!(answer["saved"].is_u64());
    }
}

#[cfg(all(unix, feature = "provider"))]
static CHAT_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

// keep-sorted start
#[cfg(all(unix, feature = "provider"))]
mod gpg;
#[cfg(all(unix, feature = "provider"))]
mod signer;
#[cfg(feature = "provider")]
mod ssh;
// keep-sorted end
