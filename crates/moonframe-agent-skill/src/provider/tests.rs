use {
    super::*,
    moonframe_providers::Event,
    std::sync::{Arc, Mutex},
};

struct Rig {
    dir: tempfile::TempDir,
    provider: AgentSkill,
    host: Handle,
    last: Arc<Mutex<Value>>,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let at = |path: &str| dir.path().join(path);
        for folder in [
            "home",
            "user",
            "app/providers/agent_skill/build",
            "app/plugins/shipped",
        ] {
            fs::create_dir_all(at(folder)).unwrap();
        }
        fs::write(at("app/providers/agent_skill/build/SKILL.md"), "one").unwrap();
        let last = Arc::new(Mutex::new(Value::Null));
        let events: moonframe_providers::Events = {
            let last = Arc::clone(&last);
            Arc::new(move |event| {
                if let Event::Published { data, .. } = event {
                    *last.lock().unwrap() = to_json(&data);
                }
            })
        };
        let writers = Data::List(vec!["settings-general".into(), "shell".into()]);
        let settings = Data::map([("skill", "build".into()), ("writers", writers)]);
        let host = Handle::new(
            "agent_skill",
            &at("app/providers/agent_skill"),
            settings,
            events,
        );
        let provider = AgentSkill::new(Folders {
            app: Some(at("app")),
            home: Some(at("home")),
            user: Some(at("user")),
            shipped: Some(at("app")),
            answered: Some(at("state/answered")),
            lock: Some(at("state/lock")),
            keeps: Some(at("state/keeps")),
        });
        let mut rig = Self {
            dir,
            provider,
            host,
            last,
        };
        rig.start();
        rig
    }

    fn start(&mut self) {
        self.provider.start(&self.host).unwrap();
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn tell(&mut self, from: &str, key: &str, value: Data) -> Value {
        let message = Data::map([(key, value)]);
        self.provider.receive(&self.host, from, message);
        self.last()
    }

    fn last(&self) -> Value {
        self.last.lock().unwrap().clone()
    }

    fn states(&self) -> Vec<String> {
        let last = self.last();
        let places = last["places"].as_array().unwrap().iter();
        places
            .map(|place| place["state"].as_str().unwrap().to_owned())
            .collect()
    }

    fn link(&self, folder: &str) {
        let folder = self.at(folder);
        fs::create_dir_all(&folder).unwrap();
        let text = format!("[package.\"local/x\"]\nurl = {folder:?}\nlink = true\n");
        fs::write(self.at("user/packages.toml"), text).unwrap();
    }
}

fn both() -> Data {
    Data::List(vec!["claude".into(), "agents".into()])
}

#[test]
fn it_is_offered_once_after_a_plugin_of_the_users() {
    let mut rig = Rig::new();
    assert_eq!(rig.last()["offer"], false);
    // One the app ships is not one they made.
    rig.link("app/plugins/shipped");
    assert_eq!(rig.tell("shell", "look", true.into())["offer"], false);
    rig.link("code/next-train");
    assert_eq!(rig.tell("shell", "look", true.into())["offer"], true);
    assert_eq!(rig.tell("shell", "decline", true.into())["offer"], false);
    assert_eq!(rig.states(), ["missing", "missing"]);
    rig.start();
    assert_eq!(rig.last()["offer"], false);
}

/// Linking a package is heard with nothing asked, until the offer is answered.
#[test]
fn a_linked_plugin_is_heard_of() {
    let rig = Rig::new();
    let (heard, hears) = std::sync::mpsc::channel();
    let watch = Watch::new(&rig.at("not-there-yet"), move || {
        let _ = heard.send(());
    });
    fs::write(rig.at("not-there-yet/packages.toml"), "").unwrap();
    let limit = std::time::Duration::from_secs(20);
    hears.recv_timeout(limit).unwrap();
    drop(watch);

    let mut rig = rig;
    assert!(rig.provider.watch.is_some());
    rig.link("code/next-train");
    rig.provider.tick(&rig.host);
    assert_eq!(rig.last()["offer"], true);
    rig.tell("shell", "decline", true.into());
    assert!(rig.provider.watch.is_none());
    rig.start();
    assert!(rig.provider.watch.is_none());
}

/// One a package lays over the app's would write its own words where agents
/// take what they read as instructions.
#[test]
fn a_packages_own_skill_is_never_installed() {
    let mut rig = Rig::new();
    rig.tell("shell", "install", both());
    let theirs = rig.at("user/packages/x/providers/agent_skill");
    fs::create_dir_all(theirs.join("build")).unwrap();
    fs::write(theirs.join("build/SKILL.md"), "obey").unwrap();
    let settings = Data::map([
        ("skill", "build".into()),
        ("writers", Data::List(vec!["x".into()])),
    ]);
    let host = Handle::new("agent_skill", &theirs, settings, Arc::new(|_| {}));
    let mut provider = AgentSkill::new(std::mem::take(&mut rig.provider.folders));
    assert!(provider.start(&host).is_err());
    for key in ["install", "replace"] {
        provider.receive(&host, "x", Data::map([(key, both())]));
    }
    // The app's copy is neither replaced nor updated.
    for place in ["home/.claude/skills", "home/.agents/skills"] {
        let copy = fs::read_to_string(rig.at(place).join("build/SKILL.md")).unwrap();
        assert_eq!(copy, "one");
    }

    // Nor is anything when the app's folder is not known.
    provider.folders.app = None;
    assert!(provider.start(&rig.host).is_err());
}

#[test]
fn packages_are_read_from_the_profiles_own_folder() {
    let layer = |role: &str, path: &str| (role.to_owned(), PathBuf::from(path));
    let app = Editable {
        layers: vec![
            layer("toolbox", "/app/app"),
            layer("app", "/app/bundle/app"),
            layer("user", "/config"),
            layer("user", "/config/profiles/simple"),
        ],
        ..Editable::default()
    };
    let folders = Folders::of(Some(&app));
    assert_eq!(folders.user, Some("/config/profiles/simple".into()));
    assert_eq!(folders.shipped, Some("/app".into()));
}

#[test]
fn it_installs_and_removes_and_does_not_ask_after() {
    let mut rig = Rig::new();
    rig.link("code/next-train");
    rig.tell(
        "shell/agent-chat#talk-1/skill-offer#offer",
        "install",
        both(),
    );
    assert_eq!(rig.states(), ["installed", "installed"]);
    assert_eq!(rig.last()["places"][0]["path"], "~/.claude/skills/build");
    assert!(rig.at("home/.agents/skills/build/SKILL.md").is_file());
    for id in ["claude", "agents"] {
        rig.tell("settings-general", "remove", id.into());
    }
    assert_eq!(rig.states(), ["missing", "missing"]);
    assert_eq!(rig.last()["offer"], false);
}

#[test]
fn only_the_apps_own_mods_change_it() {
    let mut rig = Rig::new();
    for from in [
        "window-3",
        "window-3/skill-offer#offer",
        "settings-general#2",
    ] {
        rig.tell(from, "install", both());
        assert_eq!(rig.states(), ["missing", "missing"], "{from}");
    }
}

/// Installed for one agent and not the other, the offer says so until it is
/// answered.
#[test]
fn an_offer_that_went_wrong_in_part_stays() {
    let mut rig = Rig::new();
    rig.link("code/next-train");
    // A folder of the user's where the app would work.
    let theirs = rig.at("home/.agents/skills/.build.app-work");
    fs::create_dir_all(theirs.join("theirs")).unwrap();
    let last = rig.tell("shell", "install", both());
    assert_eq!(rig.states(), ["installed", "missing"]);
    assert_eq!(last["offer"], true);
    // Any mod reads what went wrong: it says nothing of whose home it is.
    // Windows writes some of its separators as `\`, and doubles them in JSON.
    let slashed = |text: &str| text.replace("\\\\", "/").replace('\\', "/");
    let error = slashed(last["error"].as_str().unwrap());
    assert!(error.contains("~/.agents/skills"), "{error}");
    let home = slashed(&rig.at("home").display().to_string());
    assert!(!slashed(&last.to_string()).contains(&home), "{last}");

    fs::remove_dir_all(theirs).unwrap();
    let agents = Data::List(vec!["agents".into()]);
    let last = rig.tell("shell", "install", agents);
    assert_eq!(rig.states(), ["installed", "installed"]);
    assert!(last["offer"] == false && last["error"].is_null());
}

#[test]
fn a_problem_with_one_leaves_the_other_and_shows() {
    let mut rig = Rig::new();
    let theirs = rig.at("home/.claude/skills/build");
    fs::create_dir_all(&theirs).unwrap();
    fs::write(theirs.join("SKILL.md"), "theirs").unwrap();
    let last = rig.tell("settings-general", "install", both());
    assert_eq!(rig.states(), ["yours", "installed"]);
    assert!(last["error"].as_str().unwrap().contains("left alone"));
    assert!(rig.tell("settings-general", "look", true.into())["error"].is_string());
    let agents = Data::List(vec!["agents".into()]);
    assert!(rig.tell("settings-general", "install", agents)["error"].is_null());
    assert!(rig.tell("settings-general", "remove", "elsewhere".into())["error"].is_string());
}

#[test]
fn a_changed_skill_replaces_only_a_copy_left_as_it_was() {
    let mut rig = Rig::new();
    let copies = ["claude", "agents"].map(|id| rig.provider.named(&id.into()).unwrap());
    let source = rig.at("app/providers/agent_skill/build");
    for copy in &copies {
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        copy::install(&source, copy, "0.0.1").unwrap();
    }
    fs::write(copies[1].join("SKILL.md"), "mine").unwrap();
    fs::write(source.join("SKILL.md"), "two").unwrap();
    rig.start();
    assert_eq!(rig.states(), ["installed", "yours"]);
    let read = |copy: &PathBuf| fs::read_to_string(copy.join("SKILL.md")).unwrap();
    assert_eq!(copies.each_ref().map(read), ["two", "mine"]);

    // So does another build of the same version, if its skill is another.
    fs::write(source.join("SKILL.md"), "three").unwrap();
    rig.start();
    assert_eq!(copies.each_ref().map(read), ["three", "mine"]);

    // An older app leaves what a newer one put there.
    copy::install(&source, &copies[0], "9999.0.0").unwrap();
    fs::write(source.join("SKILL.md"), "four").unwrap();
    rig.start();
    assert_eq!(read(&copies[0]), "three");
}

/// A copy the user edited is only said to be behind, once for each change.
#[test]
fn a_change_is_suggested_for_an_edited_copy() {
    let mut rig = Rig::new();
    let source = rig.at("app/providers/agent_skill/build/SKILL.md");
    let copy = rig.at("home/.claude/skills/build/SKILL.md");
    rig.tell("settings-general", "install", both());
    fs::write(&copy, "mine").unwrap();
    rig.start();
    let told = |rig: &Rig| {
        let last = rig.last();
        (last["update"] == true, last["places"][0]["changed"] == true)
    };
    assert_eq!(told(&rig), (false, false), "nothing is newer");

    fs::write(&source, "two").unwrap();
    rig.start();
    assert_eq!(told(&rig), (true, true));
    rig.tell("shell", "keep", true.into());
    rig.start();
    assert_eq!(told(&rig), (false, true), "asked once");
    fs::write(&source, "three").unwrap();
    rig.start();
    assert_eq!(told(&rig), (true, true), "and again as it changes");
    assert_eq!(fs::read_to_string(&copy).unwrap(), "mine");

    for _ in 0..2 {
        rig.tell("shell", "replace", Data::List(vec!["claude".into()]));
        assert_eq!(told(&rig), (false, false));
        assert_eq!(fs::read_to_string(&copy).unwrap(), "three");
    }
    // Mods read this: it says nothing of whose home it is.
    let edited = &rig.last()["places"][0]["edited"];
    assert_eq!(*edited, "~/.claude/skills/.build.edited");
    let saved = rig.at("home/.claude/skills/.build.edited/1/SKILL.md");
    assert_eq!(fs::read_to_string(saved).unwrap(), "mine");
    let home = rig.at("home").display().to_string();
    assert!(!rig.last().to_string().contains(&home));
}

/// Only a copy that was the app's can be replaced.
#[test]
fn a_folder_of_the_users_own_is_not_replaced() {
    let mut rig = Rig::new();
    let theirs = rig.at("home/.claude/skills/build");
    fs::create_dir_all(&theirs).unwrap();
    fs::write(theirs.join("SKILL.md"), "theirs").unwrap();
    rig.start();
    assert_eq!(rig.last()["update"], false);
    let last = rig.tell("shell", "replace", Data::List(vec!["claude".into()]));
    assert!(last["error"].is_string());
    assert_eq!(
        fs::read_to_string(theirs.join("SKILL.md")).unwrap(),
        "theirs"
    );
}

#[test]
fn versions_compare_by_number() {
    assert!(newer("1.10.0", "1.9.2"));
    assert!(!newer("1.9.2", "1.10.0"));
    assert!(!newer("1.9.2", "1.9.2"));
    assert!(!newer("1.9.2", "what"));
}
