use {
    super::*,
    crate::packages::{
        self, consent, link,
        plugins::{DECLINED, install_address},
        tests::{repo, run_git, write},
    },
    moonframe_providers::CAPABILITIES_FILE,
    std::{cell::RefCell, fs},
};

thread_local! {
    /// What the app of the test on this thread declares.
    pub(super) static DECLARED: RefCell<Option<Arc<HostPermissions>>> = const { RefCell::new(None) };
}

const MOD: &str = "return mod { view = function() return ui.text 'hi' end }";
const READS: &str = "[plugin]\npermissions = ['chats.read']\n";
const BOTH: &str = "[plugin]\npermissions = ['chats.suggest', 'chats.read']\n";
const READ: &str = "Read your chats: what you and your agents write, and what their tools do. \
                    It could send them to a website.";
const SUGGEST: &str = "Put messages in the chat's box for you to send. It cannot send them.";

/// What the package at `folder` may do in the app over `own`.
fn grants(own: &Path, folder: &Path) -> Grants {
    let roots = Roots::with_packages(
        "/app".into(),
        packages::enabled_layers(own, false).0,
        Some(own.to_owned()),
    );
    let got = granted(roots.clone(), own, None);
    let all = [(false, false), (true, false), (false, true), (true, true)];
    (all.map(|(read_chats, suggest)| Grants {
        read_chats,
        suggest,
        ..Grants::default()
    }))
    .into_iter()
    .find(|grants| got == roots.clone().granting(folder, *grants))
    .unwrap()
}

/// What the user is told of `asks`.
fn said(asks: &[plugins::Ask]) -> Vec<String> {
    asks.iter().map(ToString::to_string).collect()
}

/// `repo`, committed anew with `manifest`.
fn publish(repo: &Path, manifest: &str) {
    write(repo, "moonframe.toml", manifest);
    run_git(repo, &["add", "-A"]);
    run_git(repo, &["commit", "--quiet", "-m", "Next"]);
}

/// Updates everything in `own`, answering `answer`; gives what was asked.
fn update(own: &Path, answer: bool) -> Vec<String> {
    let asked = RefCell::new(Vec::new());
    let updated = packages::update(own, None, &[], &|contents| {
        consent::choose(contents, own, false, &mut |who, name, what| {
            asked.borrow_mut().push(format!("{who} {name}: {what}"));
            Ok(answer)
        })
    });
    for (id, done) in updated.unwrap() {
        done.unwrap_or_else(|problem| panic!("{id}: {problem}"));
    }
    asked.into_inner()
}

#[test]
fn a_plugin_that_asks_for_chats_installs_only_once_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let source = repo(dir.path(), "review", &[
        ("mods/review/main.luau", MOD),
        ("moonframe.toml", BOTH),
    ]);
    let source = source.to_str().unwrap();
    let asked = RefCell::new(Vec::new());
    let refused = install_address(&own, &[], source, &|asks| {
        *asked.borrow_mut() = said(&asks);
        false
    });
    assert_eq!(refused, Err(DECLINED.to_owned()));
    assert_eq!(*asked.borrow(), [READ, SUGGEST]);
    assert!(!own.join("packages/local/review").exists());

    install_address(&own, &[], source, &|_| true).unwrap();
    let folder = own.join("packages/local/review");
    assert_eq!(grants(&own, &folder), Grants {
        read_chats: true,
        suggest: true,
        ..Grants::default()
    });
    // Turned off in the file, it is taken away.
    let file = own.join(CAPABILITIES_FILE);
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(r#"name = "review""#), "{text}");
    fs::write(&file, text.replace("on = true", "on = false")).unwrap();
    assert_eq!(grants(&own, &folder), Grants::default());
    // A file that cannot be read allows nothing.
    fs::write(&file, "on = ").unwrap();
    assert_eq!(grants(&own, &folder), Grants::default());
}

/// Its jobs run by themselves, so the user says yes to them by name, and may
/// take it back.
#[test]
fn a_plugin_has_jobs_only_while_the_user_allows_them() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let source = repo(dir.path(), "brief", &[
        ("mods/brief/main.luau", MOD),
        ("moonframe.toml", "[plugin]\npermissions = ['jobs']\n"),
    ]);
    let asked = RefCell::new(Vec::new());
    install_address(&own, &[], source.to_str().unwrap(), &|asks| {
        *asked.borrow_mut() = asks;
        true
    })
    .unwrap();
    let asked = asked.into_inner();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].what.contains("at set times"), "{asked:?}");
    let folder = own.join("packages/local/brief");
    let may = || {
        let layers = packages::enabled_layers(&own, false).0;
        let roots = Roots::with_packages("/app".into(), layers, Some(own.clone()));
        let jobs = Grants {
            jobs: true,
            ..Grants::default()
        };
        granted(roots.clone(), &own, None) == roots.granting(&folder, jobs)
    };
    assert!(may());
    let file = own.join(CAPABILITIES_FILE);
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("on = true", "on = false")).unwrap();
    assert!(!may());
}

#[test]
fn a_plugin_that_asks_for_nothing_gets_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let quiet = repo(dir.path(), "quiet", &[("mods/quiet/main.luau", MOD)]);
    install_address(&own, &[], quiet.to_str().unwrap(), &|asks| {
        assert!(asks.is_empty(), "{asks:?}");
        true
    })
    .unwrap();
    let folder = own.join("packages/local/quiet");
    assert_eq!(grants(&own, &folder), Grants::default());
    // An answer it never asked for gives it nothing either.
    let mut choices = Choices::read(&own).unwrap();
    choices.set("quiet", "packages/local/quiet", "chats.read", true, READ);
    choices.write(&own).unwrap();
    assert_eq!(grants(&own, &folder), Grants::default());
}

#[test]
fn an_update_asks_only_about_what_it_adds() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let source = repo(dir.path(), "review", &[("mods/review/main.luau", MOD)]);
    install_address(&own, &[], source.to_str().unwrap(), &|_| true).unwrap();
    let folder = own.join("packages/local/review");

    publish(&source, READS);
    assert_eq!(update(&own, true), [format!("review chats.read: {READ}")]);
    let reads = Grants {
        read_chats: true,
        ..Grants::default()
    };
    assert_eq!(grants(&own, &folder), reads);

    // One refused leaves the other as it was, and is not asked again.
    publish(&source, BOTH);
    assert_eq!(update(&own, false), [format!(
        "review chats.suggest: {SUGGEST}"
    )]);
    assert_eq!(grants(&own, &folder), reads);
    assert!(update(&own, true).is_empty());
    assert_eq!(grants(&own, &folder), reads);
}

#[test]
fn a_linked_plugin_that_starts_asking_waits_for_an_answer() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let folder = dir.path().join("draft");
    write(&folder, "mods/draft/main.luau", MOD);
    link(&own, folder.to_str().unwrap(), &|_| Ok(())).unwrap();
    let folder = folder.canonicalize().unwrap();
    write(&folder, "moonframe.toml", READS);
    assert_eq!(grants(&own, &folder), Grants::default());
    assert_eq!(update(&own, true), [format!("draft chats.read: {READ}")]);
    assert!(grants(&own, &folder).read_chats);
}

/// What an answer was about is what stands: a later version that says a
/// permission does more is not covered by it.
#[test]
fn an_answer_about_other_words_allows_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let folder = dir.path().join("draft");
    write(&folder, "mods/draft/main.luau", MOD);
    write(&folder, "moonframe.toml", READS);
    link(&own, folder.to_str().unwrap(), &|contents| {
        consent::choose(contents, &own, true, &mut |_, _, _| Ok(true))
    })
    .unwrap();
    let folder = folder.canonicalize().unwrap();
    assert!(grants(&own, &folder).read_chats);
    let mut choices = Choices::read(&own).unwrap();
    let at = place(&own, &folder);
    choices.set("draft", &at, "chats.read", true, "Read less");
    choices.write(&own).unwrap();
    assert_eq!(grants(&own, &folder), Grants::default());
}

#[test]
fn a_manifest_asks_for_what_is_known_and_is_of_one_kind() {
    let dir = tempfile::tempdir().unwrap();
    let refused = |manifest: &str| {
        write(dir.path(), "mods/x/main.luau", MOD);
        write(dir.path(), "moonframe.toml", manifest);
        Contents::read(dir.path(), "x").unwrap_err()
    };
    let unknown = refused("[plugin]\npermissions = ['chats.send']\n");
    assert!(
        unknown.contains("`chats.send`") && unknown.contains("newer Moonframe"),
        "{unknown}"
    );
    refused("[plugin]\npermission = ['chats.read']\n");
    // Unnoticed, what it needs would never hold.
    let named = refused("[plugin]\nneeds = { Simple = '1.12.0' }\n");
    assert!(named.contains("`Simple`"), "{named}");
    refused("[plugin]\n[app]\nname = 'x'\n");
    refused("");
    // One that asks and brings nothing is no package.
    let empty = dir.path().join("empty");
    write(&empty, "moonframe.toml", READS);
    assert!(Contents::read(&empty, "empty").is_err());
}

/// A package the app requires is part of it, unless it says what it asks for.
#[test]
fn a_package_the_app_requires_is_trusted() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let app = dir.path().join("app");
    write(&app, "main.luau", MOD);
    write(
        &app,
        "moonframe.toml",
        "[app]\nname = 'x'\nrequires = ['./shared']\n",
    );
    write(&app, "shared/mods/shared/main.luau", MOD);
    let shared = app.join("shared");
    for folder in [&app, &shared] {
        link(&own, folder.to_str().unwrap(), &|_| Ok(())).unwrap();
    }
    let shared = shared.canonicalize().unwrap();
    let roots = || {
        let (packages, app) = packages::enabled_layers(&own, true);
        Roots::profile("/app".into(), packages, app, None, own.clone())
    };
    let app = app.canonicalize().unwrap();
    let granted = |app| granted(roots(), &own, app);
    assert_eq!(granted(Some(&*app)), roots().trusting(&shared));
    // Not by an app that is there and does not run.
    assert_eq!(granted(None), roots());
    write(&shared, "moonframe.toml", READS);
    assert_eq!(granted(Some(&*app)), roots());
}

#[test]
fn a_plugin_gives_agents_tools_and_words_only_once_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let source = repo(dir.path(), "brain", &[
        ("mods/brain/main.luau", MOD),
        (
            "moonframe.toml",
            "[plugin]\npermissions = ['chats.tools', 'chats.brief']\n",
        ),
    ]);
    let asked = RefCell::new(Vec::new());
    install_address(&own, &[], source.to_str().unwrap(), &|asks| {
        *asked.borrow_mut() = said(&asks);
        true
    })
    .unwrap();
    assert_eq!(asked.borrow().len(), 2);
    let folder = own.join("packages/local/brain");
    let roots = Roots::with_packages("/app".into(), vec![folder.clone()], Some(own.clone()));
    let both = Grants {
        tools: true,
        brief: true,
        ..Grants::default()
    };
    let got = granted(roots.clone(), &own, None);
    assert_eq!(got, roots.granting(&folder, both));
}

#[test]
fn a_permission_of_the_app_s_own_is_asked_about_as_moonframe_s() {
    let named = |name| moonframe_core::HostPermission {
        name,
        title: "Read your desk",
        icon: "eye",
        what: "Read what is on your desk.",
    };
    let host = Arc::new(HostPermissions::new([
        named("desk.read"),
        named("desk.open"),
    ]));
    DECLARED.set(Some(host.clone()));
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let source = repo(dir.path(), "desk", &[
        ("mods/desk/main.luau", MOD),
        (
            "moonframe.toml",
            "[plugin]\npermissions = ['desk.read', 'chats.suggest']\n",
        ),
    ]);
    let asked = RefCell::new(Vec::new());
    install_address(&own, &[], source.to_str().unwrap(), &|asks| {
        *asked.borrow_mut() = said(&asks);
        true
    })
    .unwrap();
    assert_eq!(*asked.borrow(), [SUGGEST, "Read what is on your desk."]);
    assert_eq!(looks("desk.read"), ("Read your desk", "eye"));
    let folder = own.join("packages/local/desk");
    let roots = Roots::with_packages("/app".into(), vec![folder.clone()], Some(own.clone()));
    let allowed = Grants {
        suggest: true,
        host: host.granted("desk.read"),
        ..Grants::default()
    };
    let got = granted(roots.clone(), &own, None);
    assert_eq!(got, roots.clone().granting(&folder, allowed));
    // All that is loaded is kept to it.
    assert_ne!(guarded(roots.clone()), roots);
    DECLARED.set(None);
}
