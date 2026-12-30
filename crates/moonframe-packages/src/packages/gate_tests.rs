//! That [`GATE_KEYS`] holds every key a provider trusts mods by: one that is
//! missing lets a package take a trusted mod's place unasked.

use {super::*, std::collections::BTreeSet};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn folders(path: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

/// Every key read with `Mods::from_settings`, how a native provider reads
/// the mods it takes messages from.
#[test]
fn every_key_native_providers_trust_mods_by_is_a_gate() {
    let mut keys = BTreeSet::new();
    let mut left = folders(&repository().join("crates"));
    while let Some(path) = left.pop() {
        if path.is_dir() {
            left.extend(folders(&path));
        } else if path.extension().is_some_and(|kind| kind == "rs")
            && !path.ends_with("gate_tests.rs")
        {
            let text = fs::read_to_string(&path).unwrap();
            for call in text.split("from_settings(host.settings(),").skip(1) {
                keys.extend(call.trim_start().strip_prefix('"').and_then(|rest| {
                    let (key, _) = rest.split_once('"')?;
                    Some(key.to_owned())
                }));
            }
        }
    }
    assert!(keys.contains("starters"), "the search found {keys:?}");
    keys.retain(|key| !GATE_KEYS.contains(&key.as_str()));
    assert!(keys.is_empty(), "add {keys:?} to GATE_KEYS");
}

/// Every setting that names one of its app's mods, for the providers that
/// read theirs another way.
#[test]
fn every_setting_that_names_a_mod_is_a_gate() {
    let mut apps = folders(&repository().join("examples"));
    apps.extend(folders(&repository().join("apps")));
    apps.push(repository().join("app"));
    let mut missing = BTreeSet::new();
    for app in apps {
        let mods: BTreeSet<String> = [app.join("mods"), repository().join("app/mods")]
            .iter()
            .flat_map(|mods| folders(mods))
            .filter_map(|path| Some(path.file_name()?.to_str()?.to_owned()))
            .collect();
        for provider in folders(&app.join("providers")) {
            let Ok(text) = fs::read_to_string(provider.join("provider.toml")) else {
                continue;
            };
            let manifest: toml::Table = text.parse().unwrap();
            let settings = manifest.get("settings").and_then(toml::Value::as_table);
            for (key, value) in settings.into_iter().flatten() {
                let names = |name: &str| mods.contains(name);
                let gates = match value {
                    toml::Value::Array(list) => {
                        list.iter().filter_map(toml::Value::as_str).any(names)
                    },
                    toml::Value::Table(table) => table.keys().any(|name| names(name)),
                    _ => false,
                };
                if gates && !GATE_KEYS.contains(&key.as_str()) {
                    missing.insert(format!("{key} in {}", provider.display()));
                }
            }
        }
    }
    assert!(missing.is_empty(), "add to GATE_KEYS: {missing:#?}");
}

#[test]
fn the_schedules_page_is_protected_even_when_the_plugin_is_off() {
    let repo = repository();
    let user = tempfile::tempdir().unwrap();
    let folders = crate::paths::Folders {
        builtin: repo.join("app"),
        host: None,
        user: Some(user.path().to_owned()),
        profile: Some("simple".into()),
        bundled: None,
    };
    let own = folders.own().unwrap();
    // A package installed before Simple shipped the protected activity.
    let other = user.path().join("other");
    tests::write(&other, "mods/schedules/main.luau", "return mod {}");
    link(&own, other.to_str().unwrap(), &|_| Ok(())).unwrap();
    let app = repo.join("apps/simple");
    link(&own, app.to_str().unwrap(), &|_| Ok(())).unwrap();
    let writers = writers_over(&own, &folders.shipped());
    assert!(writers.iter().any(|name| name == "schedules"));
    let page = || {
        folders
            .roots()
            .folders("mods", "main.luau")
            .remove("schedules")
    };
    let shipped = repo
        .join("examples/plugins/schedules/mods/schedules")
        .canonicalize()
        .unwrap();
    assert_eq!(page(), Some(shipped.clone()));
    plugins::set_enabled_with(&own, &folders.plugins_on(), "schedules", false).unwrap();
    assert_eq!(page(), None);
    plugins::set_enabled_with(&own, &folders.plugins_on(), "schedules", true).unwrap();
    assert_eq!(page(), Some(shipped));
}

/// The starter's command, given the profile of an app bundled elsewhere,
/// can't read which mods that app trusts.
#[test]
fn a_profile_whose_app_is_elsewhere_is_not_known() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("user");
    let folders = |profile: Option<&str>| crate::paths::Folders {
        builtin: dir.path().join("app"),
        host: None,
        user: Some(user.clone()),
        profile: profile.map(str::to_owned),
        bundled: None,
    };
    let builtin = Some(vec![dir.path().join("app")]);
    assert_eq!(folders(None).known_shipped(), builtin);
    assert_eq!(folders(Some("simple")).known_shipped(), None);
    // One installed in the profile is read there.
    let app = dir.path().join("simple");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("moonframe.toml"), "[app]\nname = 'simple'\n").unwrap();
    fs::write(app.join("main.luau"), "return mod {}").unwrap();
    let own = crate::paths::profile(&user, "simple");
    link(&own, app.to_str().unwrap(), &|_| Ok(())).unwrap();
    assert_eq!(folders(Some("simple")).known_shipped(), builtin);
}

/// `moonframe DIR` runs the app in a folder of the user's, whose providers
/// name their own mods.
#[test]
fn an_app_opened_from_a_folder_names_its_trusted_mods() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("mine");
    let git = app.join("providers/git");
    fs::create_dir_all(&git).unwrap();
    fs::write(
        git.join("provider.toml"),
        "kind = 'native'\n[settings]\nwriters = ['desk']\n",
    )
    .unwrap();
    let user = dir.path().join("user");
    let folders = crate::paths::Folders {
        builtin: app,
        host: None,
        user: Some(user.clone()),
        profile: None,
        bundled: None,
    };
    let trusted = writers_over(&user, &folders.shipped());
    assert!(trusted.contains(&"desk".to_owned()), "{trusted:?}");
}

/// Simple lets the reader its windows draw follow feeds: a package's own
/// `feed-reader` is asked about, in words of its own.
#[test]
fn a_reader_that_replaces_simple_s_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let reader = dir.path().join("news/components/feed-reader.luau");
    fs::create_dir_all(reader.parent().unwrap()).unwrap();
    fs::write(reader, "return component {}").unwrap();
    let news = Contents::read(&dir.path().join("news"), "news").unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let trusted = writers_over(&dir.path().join("user"), &[
        root.join("apps/simple"),
        root.join("examples/plugins/feeds"),
    ]);
    let asked = plugins::asks(&news, &trusted);
    assert!(
        asked
            .iter()
            .any(|line| line.what.starts_with("components/feed-reader:")
                && line.what.contains("follow feeds")),
        "{asked:?}"
    );
}

/// The shell runs what a component it draws says as its own: a package that
/// brings one of the app's asks first, and one of its own name does not.
#[test]
fn a_component_that_replaces_one_the_app_draws_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let component = "return component {}";
    write("app/main.luau", "return mod {}");
    write("app/components/dialog.luau", component);
    write("app/components/notes.txt", "");
    write("looks/components/dialog.luau", component);
    write("looks/components/own-card.luau", component);
    let app = dir.path().join("app");
    let looks = Contents::read(&dir.path().join("looks"), "looks").unwrap();
    let user = dir.path().join("user");
    let over = writers_over(&user, std::slice::from_ref(&app));
    assert_eq!(looks.writers(&over).collect::<Vec<_>>(), ["drawn/dialog"]);
    let asked = plugins::asks(&looks, &over);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0]
            .what
            .starts_with("components/dialog: takes the place")
    );
    // With the app not known, any of them may be one it draws.
    assert_eq!(all_mods(&looks), ["drawn/dialog", "drawn/own-card"]);
    // An app's own component over the toolbox's is the app itself.
    write("app/moonframe.toml", "[app]\nname = 'looks'\n");
    let own = Contents::read(&app, "app").unwrap();
    assert_eq!(own.writers(&over).count(), 0);
    // One installed in a profile is that profile's app: what it draws counts.
    fs::create_dir_all(&user).unwrap();
    link(&user, app.to_str().unwrap(), &|_| Ok(())).unwrap();
    assert!(writers_over(&user, &[]).contains(&"drawn/dialog".to_owned()));
}

/// A provider trusts an instance the shell mounts (`agent-talk#shown`): a
/// package's own mod of that name would be mounted so too, and is asked about.
#[test]
fn a_mod_that_takes_the_place_of_a_trusted_instance_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let trusted = writers_over(&dir.path().join("user"), &[
        root.join("apps/simple"),
        root.join("examples/plugins/agents"),
        root.join("examples/plugins/launcher"),
    ]);
    for name in ["agents", "agent-talk", "launcher"] {
        let own = dir.path().join(name);
        let main = own.join("mods").join(name).join("main.luau");
        fs::create_dir_all(main.parent().unwrap()).unwrap();
        fs::write(main, "return mod {}").unwrap();
        let own = Contents::read(&own, name).unwrap();
        assert_eq!(own.writers(&trusted).collect::<Vec<_>>(), [name]);
        assert!(!plugins::asks(&own, &trusted).is_empty());
    }
}

#[test]
fn a_plugin_shadowing_clip_editor_asks_while_a_normal_plugin_mod_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write("studio/mods/studio/main.luau", "return mod {}");
    write("studio/components/clip-editor.luau", "return component {}");
    let studio = Contents::read(&dir.path().join("studio"), "studio").unwrap();
    let simple = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/simple");
    let trusted = writers_over(&dir.path().join("user"), &[simple]);
    assert_eq!(
        studio.writers(&trusted).collect::<Vec<_>>(),
        ["components/clip-editor"],
        "only the shadowed component is flagged, not the plugin's own mod"
    );
    let asked = plugins::asks(&studio, &trusted);
    assert!(
        asked
            .iter()
            .any(|line| line.what.starts_with("components/clip-editor:")
                && line.what.ends_with("play and save videos for you")),
        "{asked:?}"
    );
}
