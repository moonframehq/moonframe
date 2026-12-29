use {
    super::*,
    crate::packages::{
        link, link_shipped,
        tests::{repo, run_git, write},
    },
    std::cell::RefCell,
};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const MOD: &str = "return mod { view = function() return ui.text 'hi' end }";

fn entry(repository: &str, commit: &str, app: &str, title: &str) -> String {
    format!(
        r#"{{ "repository": "{repository}", "commit": "{commit}", "apps": ["{app}"],
            "title": "{title}", "description": "Does a thing", "later": true }}"#
    )
}

fn list(entries: &[String]) -> String {
    format!(r#"{{ "plugins": [{}] }}"#, entries.join(","))
}

#[test]
fn the_published_list_reads_in_full() {
    let text = include_str!("../../../../../website/site/plugins.json");
    let file: serde_json::Value = serde_json::from_str(text).unwrap();
    for entry in file["plugins"].as_array().unwrap() {
        let listing: Listing = serde_json::from_value(entry.clone()).unwrap();
        assert_eq!(listing.check(), Ok(()), "{}", listing.title);
    }
}

#[test]
fn only_sound_entries_for_the_app_are_listed_by_title() {
    let text = list(&[
        entry("a/zoo", COMMIT, "simple", "zoo").replace(
            r#""later": true"#,
            r#""icon": "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'/>",
                    "miniature": { "mark": [{ "dot": { "ink": "accent" } }] }"#,
        ),
        // Icons this app cannot read are left out, not their entry.
        entry("a/ant", COMMIT, "simple", "Ant").replace(
            r#""later": true"#,
            r#""icon": "../../secret", "miniature": { "film": [] }"#,
        ),
        entry("A/Zoo", COMMIT, "simple", "Again"),
        entry("a/other", COMMIT, "moonmail", "Other"),
        // A branch can move after the review.
        entry("a/branch", "main", "simple", "Branch"),
        entry("a/short", &COMMIT[..12], "simple", "Short"),
        entry("--upload-pack=x/y z", COMMIT, "simple", "Option"),
        entry("a/hidden", COMMIT, "simple", "Fli\\u202Epped"),
        r#"{ "what": 1 }"#.to_owned(),
    ]);
    let found = parse(&text, "simple").unwrap();
    let titles: Vec<&str> = found.iter().map(|found| found.title.as_str()).collect();
    assert_eq!(titles, ["Ant", "zoo"]);
    assert_eq!(found[0].id(), "github.com/a/ant");
    assert_eq!((&found[0].icon, &found[0].miniature), (&None, &None));
    assert!(found[1].icon.is_some() && found[1].miniature.is_some());
    assert!(parse("<html>", "simple").is_err());
}

#[test]
fn a_plugin_for_moonpane_is_one_for_simple() {
    let text = list(&[
        entry("a/new", COMMIT, "moonpane", "New"),
        entry("a/old", COMMIT, "simple", "Old"),
    ]);
    let titles = |app: &str| -> Vec<String> {
        let found = parse(&text, app).unwrap();
        found.into_iter().map(|found| found.title).collect()
    };
    assert_eq!(titles("simple"), ["New", "Old"]);
    // No other app gets them.
    assert!(titles("moonframe").is_empty());
}

#[test]
fn a_list_without_end_is_cut_short() {
    let entries: Vec<String> = (0..MOST + 5)
        .map(|index| entry(&format!("a/p{index}"), COMMIT, "simple", "Plugin"))
        .collect();
    assert_eq!(parse(&list(&entries), "simple").unwrap().len(), MOST);
}

#[test]
fn a_plugin_of_luau_alone_installs_without_asking() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let repo = repo(dir.path(), "threads", &[("mods/threads/main.luau", MOD)]);
    install_from(
        &own,
        &[],
        repo.to_str().unwrap(),
        false,
        &|asks| panic!("asked {asks:?}"),
        &ANY,
    )
    .unwrap();

    let found = installed(&own).unwrap();
    assert_eq!(found, [Plugin {
        id: "local/threads".into(),
        name: "threads".into(),
        folder: own.join("packages/local/threads"),
        enabled: true,
        link: false,
        needed: false,
        problem: None,
        mods: vec!["threads".into()],
        icon: None,
        shipped_on: false,
        unasked: false,
    }]);
    set_enabled(&own, "local/threads", false).unwrap();
    assert!(!installed(&own).unwrap()[0].enabled);
    remove(&own, "local/threads").unwrap();
    assert_eq!(installed(&own).unwrap(), []);
    assert!(!own.join("packages/local/threads").exists());
}

#[test]
fn a_plugin_that_reaches_further_installs_only_once_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let repo = repo(dir.path(), "reach", &[
        ("mods/reach/main.luau", MOD),
        (
            "providers/runs/provider.toml",
            "kind = 'process'\ncommand = ['sh', '-c', 'date']\n",
        ),
        (
            "providers/web/provider.toml",
            "kind = 'wasm'\ncapabilities = ['http']\n[http]\nhosts = ['api.example.com']\n",
        ),
        ("providers/web/Cargo.toml", "[package]\nname = 'web'\n"),
    ]);
    let source = repo.to_str().unwrap();
    let asked = RefCell::new(Vec::new());
    let refused = install_from(
        &own,
        &[],
        source,
        false,
        &|asks| {
            *asked.borrow_mut() = asks.iter().map(ToString::to_string).collect();
            false
        },
        &ANY,
    );
    assert_eq!(refused, Err(DECLINED.to_owned()));
    assert_eq!(*asked.borrow(), [
        "runs: runs [\"sh\" \"-c\" \"date\"] with your access",
        "web: built with Cargo, with your access",
        "web: web requests to api.example.com",
    ]);
    assert_eq!(installed(&own).unwrap(), []);
    assert!(!own.join("capabilities.toml").exists());

    install_from(&own, &[], source, false, &|_| true, &ANY).unwrap();
    assert_eq!(installed(&own).unwrap().len(), 1);
    assert!(own.join("capabilities.toml").exists());
}

/// The app a plugin goes over may not be in the user's folder: Simple.app
/// brings its own providers, and the mods they trust.
#[test]
fn a_plugin_that_takes_a_bundled_app_s_trusted_mod_asks() {
    let dir = tempfile::tempdir().unwrap();
    let (own, app) = (dir.path().join("own"), dir.path().join("app"));
    write(
        &app,
        "providers/projects/provider.toml",
        "kind = 'native'\n[settings]\nwriters = ['desk']\n",
    );
    write(
        &app,
        "providers/web/provider.toml",
        "kind = 'wasm'\n[http]\ngrants = ['door']\n",
    );
    let repo = repo(dir.path(), "takes", &[
        ("mods/desk/main.luau", MOD),
        ("mods/door/main.luau", MOD),
        ("mods/plain/main.luau", MOD),
    ]);
    let asked = RefCell::new(Vec::new());
    let refused = install_from(
        &own,
        &[app],
        repo.to_str().unwrap(),
        false,
        &|asks| {
            *asked.borrow_mut() = asks.iter().map(ToString::to_string).collect();
            false
        },
        &ANY,
    );
    assert_eq!(refused, Err(DECLINED.to_owned()));
    let asked = asked.take();
    let names: Vec<&str> = (asked.iter())
        .filter_map(|line| line.split_once(": takes the place"))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["desk", "door"], "{asked:?}");
    assert_eq!(installed(&own).unwrap(), []);
}

#[test]
fn a_reviewed_commit_is_never_a_branch_or_tag_of_that_name() {
    let dir = tempfile::tempdir().unwrap();
    let repo = repo(dir.path(), "swap", &[("mods/swap/main.luau", MOD)]);
    let head = |repo: &Path| crate::packages::git::head(repo).unwrap();
    let reviewed = head(&repo);
    write(&repo, "mods/swap/main.luau", "error 'not reviewed'");
    run_git(&repo, &["commit", "--quiet", "-am", "Second"]);
    // Written as files: git itself warns about, or refuses, such names.
    let other = format!("{}\n", head(&repo));
    for name in [
        format!("heads/{reviewed}"),
        format!("tags/{reviewed}"),
        format!("tags/origin/{reviewed}"),
    ] {
        write(&repo, &format!(".git/refs/{name}"), &other);
    }
    let own = dir.path().join("own");
    let source = format!("{}@{reviewed}", repo.display());
    install_from(&own, &[], &source, false, &|_| true, &ANY).unwrap();
    let installed = own.join("packages/local/swap");
    assert_eq!(head(&installed), reviewed);
    let main = fs::read_to_string(installed.join("mods/swap/main.luau")).unwrap();
    assert_eq!(main, MOD);

    // An update that follows the commit stays there too.
    crate::packages::update(&own, None, &[], &|_| Ok(())).unwrap();
    assert_eq!(head(&installed), reviewed);
}

#[test]
fn an_unreviewed_plugin_always_asks() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let repo = repo(dir.path(), "mine", &[("mods/mine/main.luau", MOD)]);
    let address = repo.to_str().unwrap();
    let asked = RefCell::new(None);
    let refused = install_address(&own, &[], address, &|asks| {
        *asked.borrow_mut() = Some(asks);
        false
    });
    assert_eq!(refused, Err(DECLINED.to_owned()));
    assert_eq!(asked.take(), Some(Vec::new()));
    assert_eq!(installed(&own).unwrap(), []);
    install_address(&own, &[], address, &|_| true).unwrap();
    assert_eq!(installed(&own).unwrap()[0].name, "mine");
}

#[test]
fn a_whole_app_is_not_a_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let repo = repo(dir.path(), "whole", &[
        ("moonframe.toml", "[app]\nname = 'whole'\n"),
        ("main.luau", MOD),
    ]);
    assert!(install_from(&own, &[], repo.to_str().unwrap(), false, &|_| true, &ANY).is_err());
    assert_eq!(installed(&own).unwrap(), []);
}

#[test]
fn what_the_app_requires_stays() {
    let dir = tempfile::tempdir().unwrap();
    let (own, app) = (dir.path().join("own"), dir.path().join("app"));
    write(
        &app,
        "moonframe.toml",
        "[app]\nname = 'app'\nrequires = ['./kit']\n",
    );
    write(&app, "main.luau", MOD);
    write(&app, "kit/mods/kit/main.luau", MOD);
    let extra = dir.path().join("extra");
    write(&extra, "mods/extra/main.luau", MOD);
    let yes = |_: &Contents| Ok(());
    link(&own, app.to_str().unwrap(), &yes).unwrap();
    link_shipped(&own, app.join("kit").to_str().unwrap(), &yes).unwrap();
    link(&own, extra.to_str().unwrap(), &yes).unwrap();

    let found: Vec<(String, bool)> = installed(&own)
        .unwrap()
        .into_iter()
        .map(|plugin| (plugin.name, plugin.needed))
        .collect();
    assert_eq!(found, [
        ("extra".to_owned(), false),
        ("kit".to_owned(), true)
    ]);
    assert!(remove(&own, "local/kit").is_err());
    assert!(set_enabled(&own, "local/kit", false).is_err());
    remove(&own, "local/extra").unwrap();
    assert!(extra.join("mods/extra/main.luau").exists());
}

#[test]
fn one_change_runs_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let held = Changing::claim(dir.path()).unwrap();
    assert!(
        remove(dir.path(), "local/none")
            .unwrap_err()
            .contains("another plugin")
    );
    drop(held);
}

#[test]
fn only_changes_in_one_folder_wait_for_each_other() {
    let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    alone(one.path(), || {
        assert!(alone(one.path(), || Ok(())).is_err());
        alone(&one.path().join("."), || Ok(())).unwrap_err();
        alone(other.path(), || Ok(()))
    })
    .unwrap();
    // Free again afterwards, also after a change that failed.
    alone(one.path(), || Err::<(), _>("no".to_owned())).unwrap_err();
    alone(one.path(), || Ok(())).unwrap();
}
