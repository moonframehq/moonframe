use {
    crate::packages::{
        link,
        plugins::{DECLINED, install_with, installed as plugins_in},
        repositories::*,
        tests::{repo, run_git, write},
    },
    serde_json::json,
    std::cell::Cell,
};

const MOD: &str = "return mod { view = function() return ui.text 'hi' end }";
const LIST: &str = r#"{
    "name": "Acme",
    "apps": ["simple"],
    "plugins": [
        { "folder": "plugins/clock", "title": "The Clock", "description": "The time" },
        { "folder": "tally", "access": "Runs a script", "apps": ["simple", "moonframe"] },
        { "folder": "other", "apps": ["elsewhere"] },
        { "folder": "../out" },
        { "folder": "tally/.git" },
        { "folder": "/etc" },
        { "folder": "a/tally" },
        { "folder": "Upper" },
        { "folder": "hidden", "title": "Fli\u202Epped" },
        { "from": "a later Moonframe" }
    ]
}"#;

struct Place {
    _dir: tempfile::TempDir,
    own: PathBuf,
    cache: PathBuf,
    repo: PathBuf,
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo(dir.path(), "plugins", &[
            (INDEX, LIST),
            ("plugins/clock/mods/clock/main.luau", MOD),
            ("tally/main.luau", MOD),
            ("tally/README.md", "Counts"),
            ("private-notes.txt", "of nobody's business"),
        ]);
        // As the hosts of git repositories do.
        run_git(&repo, &["config", "uploadpack.allowFilter", "true"]);
        run_git(&repo, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
        Self {
            own: dir.path().join("own"),
            cache: dir.path().join("cache"),
            repo,
            _dir: dir,
        }
    }

    fn add(&self) -> Repository {
        add(
            &self.own,
            &self.cache,
            self.repo.to_str().unwrap(),
            Some("simple"),
        )
        .unwrap()
        .unwrap()
    }

    fn change(&self, file: &str, text: &str) {
        write(&self.repo, file, text);
        run_git(&self.repo, &["add", "-A"]);
        run_git(&self.repo, &["commit", "--quiet", "-m", "Next"]);
    }

    fn install(&self, listing: &Listing, yes: bool) -> Result<(), String> {
        let meets = Meets {
            on: &[],
            ask: &|_| true,
        };
        install_with(&self.own, &[], listing, &|_| yes, &meets)
    }

    fn update(&self) -> Vec<Result<Updated, String>> {
        let done = update(&self.own, &self.cache, None, &|_| Ok(())).unwrap();
        done.into_iter().map(|(_, updated)| updated).collect()
    }
}

/// How many of `clone`'s files are there, without fetching the others.
fn files_in(clone: &Path) -> usize {
    let listed = crate::packages::git::git(clone, &[
        "cat-file",
        "--batch-all-objects",
        "--batch-check=%(objecttype)",
    ]);
    listed
        .unwrap()
        .lines()
        .filter(|kind| *kind == "blob")
        .count()
}

#[test]
fn one_repository_lists_its_plugins_and_fetches_only_the_one_installed() {
    let place = Place::new();
    let added_now = place.add();
    assert_eq!(added_now.name, "Acme");
    assert!(!added_now.stale);
    let titles: Vec<&str> = (added_now.plugins.iter())
        .map(|one| one.title.as_str())
        .collect();
    assert_eq!(titles, ["Tally", "The Clock"]);
    let [tally, clock] = &added_now.plugins[..] else {
        panic!("two plugins");
    };
    assert_eq!(tally.id(), format!("repository/{}/tally", added_now.id));
    assert_eq!(
        (clock.unreviewed(), clock.repository()),
        (Some(&*added_now.id), None)
    );
    let clone = clock.origin.as_ref().unwrap().clone.clone();
    assert_eq!(files_in(&clone), 1, "the list alone");

    // Nobody reviewed it: always asked, though it only draws.
    assert_eq!(place.install(clock, false), Err(DECLINED.to_owned()));
    assert_eq!(plugins_in(&place.own).unwrap(), []);
    place.install(clock, true).unwrap();
    assert!(place.install(clock, true).is_err(), "twice");
    let found = plugins_in(&place.own).unwrap();
    assert_eq!((found.len(), &found[0].id), (1, &clock.id()));
    assert_eq!(found[0].mods, ["clock"]);
    assert_eq!(found[0].problem, None);
    assert!(!found[0].folder.join("private-notes.txt").exists());

    // One with its mod at its root is that mod.
    place.install(tally, true).unwrap();
    assert_eq!(plugins_in(&place.own).unwrap()[1].mods, ["tally"]);

    // Taking the repository away leaves what was installed.
    remove(&place.own, &added_now.id).unwrap();
    assert!(remove(&place.own, &added_now.id).is_err());
    assert_eq!(added(&place.own, &place.cache, None).unwrap(), []);
    assert_eq!(plugins_in(&place.own).unwrap().len(), 2);
    assert!(place.update().iter().all(Result::is_err));
}

#[test]
fn what_was_fetched_shows_without_the_network() {
    let place = Place::new();
    let before = place.add();
    let away = place.repo.with_file_name("away");
    fs::rename(&place.repo, &away).unwrap();
    let read = || added(&place.own, &place.cache, Some("simple")).unwrap();
    assert_eq!(read(), std::slice::from_ref(&before));
    assert!(refresh(&place.own, &place.cache, &before.id, None).is_err());
    assert_eq!(
        read(),
        std::slice::from_ref(&before),
        "a failure takes nothing away"
    );
    assert_eq!(
        added(&place.own, &place.cache, None).unwrap()[0]
            .plugins
            .len(),
        3
    );

    // The cache may be emptied at any time.
    fs::remove_dir_all(&place.cache).unwrap();
    let empty = read().remove(0);
    assert!(empty.stale && empty.plugins.is_empty());
    fs::rename(&away, &place.repo).unwrap();
    let again = refresh(&place.own, &place.cache, &before.id, Some("simple")).unwrap();
    assert_eq!(again, before);
}

#[test]
fn interrupted_catalog_refresh_recovers_under_the_cache_lock() {
    let place = Place::new();
    let before = place.add();
    let kept = &before.source;
    let clone = clone::path(kept);
    let refresh = || refresh(&place.own, &place.cache, &before.id, Some("simple"));
    let held = hold(&Job::new(&|| false), kept).unwrap();
    // A forced exit can leave the shallow boundary locked. No other cache
    // consumer may disturb it while the original job still has the clone.
    write(&clone, "shallow.lock", "interrupted");
    write(&clone, "unrelated.lock", "keep");
    let attempts = Cell::new(0);
    let cancelled = || {
        attempts.set(attempts.get() + 1);
        attempts.get() > 1
    };
    let error = refresh_while(&place.own, &place.cache, &before.id, None, &cancelled).unwrap_err();
    assert!(error.contains("cancelled"), "{error}");
    assert!(clone.join("shallow.lock").is_file());
    drop(held);

    place.change(INDEX, &LIST.replace("Acme", "Recovered"));
    assert_eq!(refresh().unwrap().name, "Recovered");
    assert!(!clone.join("shallow.lock").exists());
    assert_eq!(
        fs::read_to_string(clone.join("unrelated.lock")).unwrap(),
        "keep"
    );
    assert_eq!(
        added(&place.own, &place.cache, Some("simple")).unwrap()[0].name,
        "Recovered"
    );
}

#[cfg(unix)]
#[test]
fn catalog_recovery_does_not_follow_redirected_cache_paths() {
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join("kept");
    let clone = clone::path(&kept);
    let other = dir.path().join("other");
    write(&other, "at.lock", "in use");
    fs::create_dir_all(clone.join("refs")).unwrap();
    std::os::unix::fs::symlink(&other, clone.join("refs/moonframe")).unwrap();
    let error = hold(&Job::new(&|| false), &kept).unwrap_err();
    assert!(error.contains("symlink"), "{error}");
    assert_eq!(fs::read_to_string(other.join("at.lock")).unwrap(), "in use");
}

#[test]
fn a_list_that_breaks_leaves_the_one_before() {
    let place = Place::new();
    let before = place.add();
    place.change(INDEX, "{ not json");
    let again = refresh(&place.own, &place.cache, &before.id, None);
    assert!(again.unwrap_err().contains(INDEX));
    let kept = added(&place.own, &place.cache, Some("simple")).unwrap();
    assert_eq!(kept[0].plugins, before.plugins);
}

#[test]
fn an_update_replaces_only_the_plugins_that_changed() {
    let place = Place::new();
    let listed = place.add();
    for plugin in &listed.plugins {
        place.install(plugin, true).unwrap();
    }
    // Something else in the repository changed.
    place.change("README.md", "Plugins");
    assert!(matches!(place.update()[..], [
        Ok(Updated::Current(_)),
        Ok(Updated::Current(_))
    ]));

    let newer = MOD.replace("hi", "newer");
    place.change("plugins/clock/mods/clock/main.luau", &newer);
    let main = || {
        let plugin = plugins_in(&place.own).unwrap().remove(0);
        fs::read_to_string(plugin.folder.join("mods/clock/main.luau")).unwrap()
    };
    // Refused, it stays as it was, and is asked about again.
    let asked = Cell::new(0);
    let no = |contents: &Contents| {
        // The one that did not change is only checked again.
        if contents.asking == crate::packages::contents::Asking::Recheck {
            return Ok(());
        }
        asked.set(asked.get() + 1);
        Err("declined".to_owned())
    };
    for _ in 0..2 {
        update(&place.own, &place.cache, None, &no).unwrap();
    }
    assert_eq!((asked.get(), main()), (2, MOD.to_owned()));
    assert!(matches!(place.update()[..], [
        Ok(Updated::Moved { .. }),
        Ok(Updated::Current(_))
    ]));
    assert_eq!(main(), newer);
    assert!(matches!(place.update()[0], Ok(Updated::Current(_))));
}

#[test]
fn an_update_leaves_a_plugin_that_was_changed_here() {
    let place = Place::new();
    let clock = place.add().plugins.remove(1);
    place.install(&clock, true).unwrap();
    let main = plugins_in(&place.own).unwrap()[0]
        .folder
        .join("mods/clock/main.luau");
    let newer = MOD.replace("hi", "newer");
    place.change("plugins/clock/mods/clock/main.luau", &newer);

    // Also one changed while the user was asked.
    let during = |_: &Contents| {
        fs::write(&main, "mine").unwrap();
        Ok(())
    };
    for approve in [&during as Approve, &|_: &Contents| panic!("asked")] {
        let done = update(&place.own, &place.cache, None, approve).unwrap();
        let problem = done[0].1.as_ref().unwrap_err();
        assert!(problem.contains("changed here"), "{problem}");
        assert_eq!(fs::read_to_string(&main).unwrap(), "mine");
    }
    fs::write(&main, MOD).unwrap();
    // Nor is anything added there lost, under names a build uses too.
    let folder = plugins_in(&place.own).unwrap().remove(0).folder;
    for file in [
        "mods/target/main.luau",
        ".claude/notes.md",
        "mods/clock/Cargo.lock",
    ] {
        write(&folder, file, "mine");
        assert!(place.update()[0].is_err(), "{file}");
        fs::remove_file(folder.join(file)).unwrap();
    }
    // Put back as it was, with what a build leaves, it is updated.
    for file in ["Cargo.lock", "target/debug/out"] {
        write(&folder.join("providers/runs"), file, "built");
    }
    write(&folder, "mods/.DS_Store", "seen");
    assert!(matches!(place.update()[..], [Ok(Updated::Moved { .. })]));
    assert_eq!(fs::read_to_string(&main).unwrap(), newer);
}

#[test]
fn an_update_asks_about_a_package_linked_inside_a_plugin() {
    let place = Place::new();
    place.change("plugins/clock/extras/helper/main.luau", MOD);
    let clock = place.add().plugins.remove(1);
    place.install(&clock, true).unwrap();
    let helper = plugins_in(&place.own).unwrap()[0]
        .folder
        .join("extras/helper");
    link(&place.own, helper.to_str().unwrap(), &|_| Ok(())).unwrap();
    place.change(
        "plugins/clock/extras/helper/providers/runs/provider.toml",
        "kind = 'process'\ncommand = ['sh', '-c', 'date']\n",
    );
    // A folder with its mod at its root is that mod alone.
    run_git(&place.repo, &[
        "rm",
        "-q",
        "plugins/clock/extras/helper/main.luau",
    ]);
    place.change("README.md", "Next");
    let shown = Cell::new(false);
    let approve = |contents: &Contents| {
        shown.set(contents.to_string().contains("date"));
        Err("declined".to_owned())
    };
    update(&place.own, &place.cache, None, &approve).unwrap();
    assert!(shown.get(), "what the helper would run was not shown");
}

#[test]
fn a_plugin_is_installed_by_name_after_the_cache_was_emptied() {
    let place = Place::new();
    let id = place.add().id;
    assert!(names(&place.own, "clock").unwrap());
    assert!(names(&place.own, &format!("{id}/clock")).unwrap());
    assert!(!names(&place.own, "owner/repo").unwrap());
    fs::remove_dir_all(&place.cache).unwrap();
    assert!(find(&place.own, &place.cache, "clock").unwrap().is_none());
    let done = cli::install_from(&place.own, &place.cache, "clock", &|_| Ok(()));
    assert_eq!(done, Ok(Some(format!("repository/{id}/clock"))));
    let none = cli::install_from(&place.own, &place.cache, "nothing", &|_| Ok(()));
    assert!(none.unwrap_err().contains("neither"));
}

#[test]
fn what_a_repository_answers_is_read_up_to_a_limit() {
    let place = Place::new();
    let clone = place.add().plugins[0]
        .origin
        .as_ref()
        .unwrap()
        .clone
        .clone();
    let read = |most| {
        clone::read(
            &Job::new(&|| false),
            &clone,
            "refs/moonframe/at",
            INDEX,
            most,
        )
    };
    assert!(read(LIST.len() as u64).unwrap().is_some());
    assert!(read(LIST.len() as u64 - 1).unwrap_err().contains("over"));
    // A manifest as large is left out, with what else is wrong with it.
    run_git(&place.repo, &["rm", "--quiet", INDEX]);
    write(&place.repo, "tally/moonframe.toml", "[plugin]\n");
    let huge = format!("[plugin]\n#{}", "x".repeat(300 * 1024));
    place.change("plugins/clock/moonframe.toml", &huge);
    let found = refresh(&place.own, &place.cache, "local/none", None);
    assert!(found.is_err());
    assert_eq!(place.add().plugins.len(), 1);
}

#[test]
fn a_plugin_that_did_not_change_is_still_asked_about() {
    let place = Place::new();
    let clock = place.add().plugins.remove(1);
    place.install(&clock, true).unwrap();
    let no = |contents: &Contents| {
        assert_eq!(contents.asking, crate::packages::contents::Asking::Recheck);
        Err("declined".to_owned())
    };
    let done = update(&place.own, &place.cache, None, &no).unwrap();
    assert_eq!(done[0].1, Err("declined".to_owned()));
}

#[test]
fn a_name_only_a_clone_can_tell_is_left_to_the_install() {
    let dir = tempfile::tempdir().unwrap();
    let (own, cache) = (dir.path().join("own"), dir.path().join("cache"));
    let one = repo(dir.path(), "one", &[("main.luau", MOD)]);
    let commit = crate::packages::git::head(&one).unwrap();
    let address = format!("{}@{}", one.display(), short(&commit));
    let done = cli::install_from(&own, &cache, &address, &|_| Ok(()));
    assert_eq!(done, Ok(Some("local/one".to_owned())));
}

#[test]
fn apps_that_share_a_clone_wait_for_one_another() {
    let place = Place::new();
    let id = place.add().id;
    std::thread::scope(|scope| {
        let all: Vec<_> = (0..6)
            .map(|_| scope.spawn(|| refresh(&place.own, &place.cache, &id, None)))
            .collect();
        for one in all {
            assert_eq!(one.join().unwrap().unwrap().plugins.len(), 3);
        }
    });
}

#[test]
fn a_list_too_large_to_read_is_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = "<path d='M0 0'/>".repeat(1000);
    let icon = format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'>{path}</svg>");
    for at in 0..280 {
        write(root, &format!("p{at}/moonframe.toml"), "[plugin]\n");
        write(root, &format!("p{at}/icon.svg"), &icon);
    }
    let problem = make_index(root, &|_| None).unwrap_err();
    assert!(problem.contains("icons smaller"), "{problem}");
    // Without a list, the app makes one that it can read.
    run_git(root, &["init", "--quiet"]);
    run_git(root, &["add", "-A"]);
    run_git(root, &["commit", "--quiet", "-m", "First"]);
    let (own, cache) = (root.join("own"), root.join("cache"));
    let found = add(&own, &cache, root.to_str().unwrap(), None)
        .unwrap()
        .unwrap();
    assert_eq!(found.plugins.len(), 280);
    let icons = found
        .plugins
        .iter()
        .filter(|one| one.icon.is_some())
        .count();
    assert!((1..280).contains(&icons), "{icons}");
}

#[cfg(unix)]
#[test]
fn a_plugin_can_not_bring_the_repository_git_uses_in_its_folder() {
    let place = Place::new();
    let ran = place.cache.with_file_name("ran");
    let config = format!(
        "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tworktree = {}\n\tfsmonitor = \"touch '{}'; false\"\n",
        place.repo.join("plugins/clock").display(),
        ran.display()
    );
    // Under every name git may look for one, the plugin's own folder too.
    for inside in ["", "in-a-plugin-repository/", "none/", "git/none/"] {
        for (file, text) in [
            ("HEAD", "ref: refs/heads/main\n"),
            ("config", config.as_str()),
            ("objects/keep", ""),
            ("refs/keep", ""),
        ] {
            write(&place.repo, &format!("plugins/clock/{inside}{file}"), text);
        }
    }
    place.change("README.md", "Next");
    let clock = place.add().plugins.remove(1);
    // The app runs git there to tell what it holds, before anyone is asked.
    assert!(place.install(&clock, false).is_err());
    assert!(!ran.exists(), "ran before the user was asked");
    place.install(&clock, true).unwrap();
    let folder = plugins_in(&place.own).unwrap().remove(0).folder;
    for args in [&["status"][..], &["ls-files", "--others"], &["log"]] {
        assert!(
            crate::packages::git::git(&folder, args).is_err(),
            "{args:?}"
        );
    }
    assert!(!ran.exists());
}

#[test]
fn a_repository_without_a_list_is_not_added() {
    let dir = tempfile::tempdir().unwrap();
    let (own, cache) = (dir.path().join("own"), dir.path().join("cache"));
    let one = repo(dir.path(), "one", &[("main.luau", MOD)]);
    let address = one.to_str().unwrap();
    assert_eq!(add(&own, &cache, address, None), Ok(None));
    assert!(
        add(
            &own,
            &cache,
            dir.path().join("none").to_str().unwrap(),
            None
        )
        .is_err()
    );
    assert_eq!(added(&own, &cache, None).unwrap(), []);
    // Nor is anything of either left.
    let left = fs::read_dir(cache.join(DIR)).unwrap().flatten();
    assert_eq!(left.filter(|entry| entry.path().is_dir()).count(), 0);
}

#[test]
fn a_repository_without_a_list_is_searched_by_its_folders() {
    let place = Place::new();
    run_git(&place.repo, &["rm", "--quiet", INDEX]);
    let icon = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'/>";
    for (file, text) in [
        ("plugins/clock/icon.svg", icon),
        (
            "plugins/clock/moonframe.toml",
            "[plugin]\ntitle = \"Clock\"\n",
        ),
        // Inside a plugin, not one of its own.
        ("plugins/clock/tests/sample/moonframe.toml", "[plugin]\n"),
        ("whole/moonframe.toml", "[app]\nname = \"whole\"\n"),
        // An app's icon, which can be large, is never fetched.
        ("whole/icon.svg", "<svg/>"),
        ("broken/moonframe.toml", "[plugin"),
        ("broken/main.luau", MOD),
    ] {
        write(&place.repo, file, text);
    }
    // `tally` has no manifest, so it may be anything.
    place.change("private-notes.txt", "of nobody's business, still");
    let found = place.add();
    assert_eq!(found.name, "plugins");
    let [clock] = &found.plugins[..] else {
        panic!("one plugin: {:?}", found.plugins);
    };
    assert_eq!((&*clock.title, clock.icon.is_some()), ("Clock", true));
    // Three manifests and one icon, none of the code.
    let clone = &clock.origin.as_ref().unwrap().clone;
    assert_eq!(files_in(clone), 4);
    place.install(clock, true).unwrap();
    assert_eq!(plugins_in(&place.own).unwrap()[0].mods, ["clock"]);

    // A list that comes later is used instead.
    place.change(INDEX, LIST);
    let listed = refresh(&place.own, &place.cache, &found.id, Some("simple")).unwrap();
    assert_eq!((&*listed.name, listed.plugins.len()), ("Acme", 2));
}

#[test]
fn a_plugin_is_found_by_its_name_or_its_id() {
    let place = Place::new();
    let id = place.add().id;
    let named = |query: &str| {
        let found = find(&place.own, &place.cache, query).unwrap();
        found.map(|listing| listing.title)
    };
    let clock = Some("The Clock".to_owned());
    assert_eq!(named("clock"), clock);
    assert_eq!(named(&format!("{id}/clock")), clock);
    assert_eq!(named(&format!("repository/{id}/clock")), clock);
    assert_eq!(named(&id), None);
}

#[cfg(unix)]
#[test]
fn a_link_out_of_a_plugin_is_refused() {
    let place = Place::new();
    let listed = place.add();
    std::os::unix::fs::symlink("../../private-notes.txt", place.repo.join("tally/notes")).unwrap();
    place.change("tally/README.md", "Counts more");
    let again = refresh(&place.own, &place.cache, &listed.id, Some("simple")).unwrap();
    let refused = place.install(&again.plugins[0], true).unwrap_err();
    assert!(refused.contains("a link"), "{refused}");
    assert_eq!(plugins_in(&place.own).unwrap(), []);
}

#[test]
fn the_list_is_written_from_what_the_plugins_say() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "plugins/clock/mods/clock/main.luau", MOD);
    write(
        root,
        "plugins/clock/moonframe.toml",
        "[plugin]\ntitle = \"Clock\"\ndescription = \"The time\"\n",
    );
    write(root, "word-count/main.luau", MOD);
    write(root, "whole/moonframe.toml", "[app]\nname = \"whole\"\n");
    write(root, "docs/notes.md", "Not a plugin");
    let mark = json!({ "mark": [{ "dot": { "ink": "accent" } }] });
    let draw = |_: &Path| Some(mark.clone());
    let made = make_index(root, &draw).unwrap();
    let read: serde_json::Value = serde_json::from_str(&made).unwrap();
    assert_eq!(
        read,
        json!({ "plugins": [
            { "folder": "plugins/clock", "title": "Clock", "description": "The time",
              "miniature": mark },
            { "folder": "word-count", "title": "Word Count", "miniature": mark },
        ] })
    );

    // What was written by hand stays, and it settles.
    let by_hand = made
        .replacen(
            '{',
            "{ \"name\": \"Mine\", \"apps\": [\"simple\"], \"later\": 1,",
            1,
        )
        .replace("\"Word Count\"", "\"Words\", \"description\": \"Counts\"");
    write(root, INDEX, &by_hand);
    let again = make_index(root, &|_| None).unwrap();
    let read: serde_json::Value = serde_json::from_str(&again).unwrap();
    assert_eq!((&read["name"], &read["later"]), (&json!("Mine"), &json!(1)));
    assert_eq!(read["plugins"][1]["title"], "Words");
    assert_eq!(read["plugins"][1]["description"], "Counts");
    assert_eq!(read["plugins"][1]["miniature"], mark);
    write(root, INDEX, &again);
    assert_eq!(make_index(root, &|_| None).unwrap(), again);

    assert!(make_index(&root.join("word-count"), &draw).is_err());
    assert!(make_index(&root.join("docs"), &draw).is_err());
}

#[test]
fn a_plugin_of_a_repository_is_not_fetched_again_as_one_of_its_own() {
    let place = Place::new();
    let listing = place.add().plugins.remove(0);
    place.install(&listing, true).unwrap();
    let id = listing.id();
    let found = plugins::versions(&place.own, &[]).unwrap();
    assert!(found.by_address.is_empty() && found.newer.is_empty());
    let ask = |_| panic!("asked");
    assert!(plugins::update_address(&place.own, &[], &id, &ask).is_err());
    let folder = place.own.join(crate::packages::DIR).join(&id);
    assert!(!folder.join("tally").exists());
}

#[test]
fn a_plugin_for_a_later_moonframe_is_listed_as_such_and_not_fetched() {
    let place = Place::new();
    run_git(&place.repo, &["rm", "--quiet", INDEX]);
    let manifest = "[plugin]\npermissions = ['chats.hum']\n";
    place.change("plugins/clock/moonframe.toml", manifest);
    let needs = |found: &Repository| {
        let clock = found.plugins.iter().find(|one| one.title == "Clock");
        clock.unwrap().needs()
    };
    let found = place.add();
    assert_eq!(needs(&found).as_deref(), Some("a newer Moonframe"));
    assert!(place.install(&found.plugins[0], true).is_err());
    assert!(!place.own.join("packages").exists());

    // The list it writes says so as well.
    let list = make_index(&place.repo, &|_| None).unwrap();
    place.change(INDEX, &list);
    let listed = refresh(&place.own, &place.cache, &found.id, Some("simple")).unwrap();
    assert_eq!(needs(&listed).as_deref(), Some("a newer Moonframe"));

    // As does one that names it, with what only that one can read.
    let manifest = "[plugin]\nmoonframe = '999.0'\nhums = true\n";
    place.change("plugins/clock/moonframe.toml", manifest);
    let list = make_index(&place.repo, &|_| None).unwrap();
    place.change(INDEX, &list);
    let listed = refresh(&place.own, &place.cache, &found.id, Some("simple")).unwrap();
    assert_eq!(needs(&listed).as_deref(), Some("Moonframe 999.0"));
}

#[test]
fn configuration_set_registers_catalogs_as_one_offline_change() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path();
    let cache = own.join("cache");
    let sources = ["ssh://git@github.com/example/tools.git".to_owned()];
    register(own, &sources, true).unwrap();
    assert!(!own.join(FILE).exists());
    register(own, &sources, false).unwrap();
    register(own, &sources, false).unwrap();
    let found = added(own, &cache, Some("simple")).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "github.com/example/tools");
    assert!(found[0].stale);
    let conflict = [
        "https://example.org/team/catalog".to_owned(),
        "https://github.com/example/tools".to_owned(),
    ];
    assert!(register(own, &conflict, false).is_err());
    assert_eq!(added(own, &cache, Some("simple")).unwrap(), found);
    assert!(!cache.exists());
}

#[test]
fn removed_catalog_cannot_redirect_an_installed_plugin() {
    let place = Place::new();
    let catalog = place.add();
    place.install(&catalog.plugins[0], true).unwrap();
    remove(&place.own, &catalog.id).unwrap();
    let replacement = place.repo.with_file_name("other").join("plugins");
    let sources = [replacement.display().to_string()];
    for preview in [true, false] {
        assert!(register(&place.own, &sources, preview).is_err());
        assert!(
            register(
                &place.own,
                &[format!("{}@other", place.repo.display())],
                preview
            )
            .is_err()
        );
    }
    register(&place.own, &[place.repo.display().to_string()], false).unwrap();
    let mut list = List::read(&place.own).unwrap();
    list.package
        .get_mut(&catalog.plugins[0].id())
        .unwrap()
        .reference = Some("pinned".into());
    list.write(&place.own).unwrap();
    assert!(
        place.update()[0]
            .as_ref()
            .is_err_and(|error| error.contains("source or ref"))
    );
}

#[test]
fn concurrent_catalog_registrations_keep_both_sources() {
    const CHILD: &str = "MOONFRAME_CATALOG_TEST_PARENT";
    if let Some(own) = std::env::var_os(CHILD) {
        register(
            Path::new(&own),
            &["https://example.org/team/child".into()],
            false,
        )
        .unwrap();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "packages::repositories::tests::concurrent_catalog_registrations_keep_both_sources",
        ])
        .env(CHILD, dir.path())
        .spawn()
        .unwrap();
    register(
        dir.path(),
        &["https://example.org/team/parent".into()],
        false,
    )
    .unwrap();
    assert!(child.wait().unwrap().success());
    let added = Added::read(dir.path()).unwrap();
    assert!(added.repository.contains_key("example.org/team/parent"));
    assert!(added.repository.contains_key("example.org/team/child"));
}
