//! Local requirements (`./` or `../` in `[app] requires`) of a linked app
//! that are not yet listed in `packages.toml`.
//!
//! A linked app is a local checkout used in place so edits and pulls take
//! effect immediately. When its `moonframe.toml` adds a requirement shipped
//! beside it in the same repository, loading it here keeps existing profiles
//! working without re-linking or re-running `app update`.
//!
//! Cloned (non-linked) apps never use this path: their new requirements stay
//! behind `app update` and user approval. Remote requirements (`owner/repo`)
//! are skipped here too.

use {
    super::{App, List, beside},
    std::{
        collections::BTreeSet,
        path::{Path, PathBuf},
    },
};

/// Beside requirements of a linked app `app_folder` that are not already
/// listed in `list` (whether enabled or disabled).
pub(super) fn unlisted_beside(
    list: &List,
    user: &Path,
    app_folder: &Path,
    manifest: &App,
) -> Vec<PathBuf> {
    if manifest.requires.is_empty() {
        return Vec::new();
    }
    let known: BTreeSet<PathBuf> = list
        .package
        .iter()
        .map(|(id, entry)| canonical(entry.folder(user, id)))
        .collect();
    let mut seen = BTreeSet::new();
    let mut extra = Vec::new();
    for source in &manifest.requires {
        let path = match beside(Some(app_folder), source) {
            Ok(Some(path)) => path,
            Ok(None) => continue,
            Err(problem) => {
                tracing::warn!("required package `{source}`: {problem}");
                continue;
            },
        };
        if !path.is_dir() {
            tracing::warn!("required package folder {} is missing", path.display());
            continue;
        }
        let real = canonical(path);
        if known.contains(&real) || !seen.insert(real.clone()) {
            continue;
        }
        match App::read(&real) {
            Ok(None) => extra.push(real),
            Ok(Some(_)) => {
                tracing::warn!("required package {} is an app; left out", real.display());
            },
            Err(problem) => tracing::warn!("{problem}"),
        }
    }
    extra
}

/// Assigns each unlisted beside requirement the same `local/<name>` id that
/// [`super::link_shipped`] would record in `packages.toml`, so layer priority
/// does not shift when `app update` links it later.
pub(super) fn unlisted_with_ids(
    list: &List,
    user: &Path,
    app_folder: &Path,
    manifest: &App,
) -> Vec<(String, PathBuf)> {
    let mut taken: BTreeSet<String> = list.package.keys().cloned().collect();
    let mut pairs = Vec::new();
    for path in unlisted_beside(list, user, app_folder, manifest) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let mut id = format!("local/{name}");
        let mut n = 1;
        while taken.contains(&id) {
            n += 1;
            id = format!("local/{name}-{n}");
        }
        taken.insert(id.clone());
        pairs.push((id, path));
    }
    pairs
}

/// Unlisted beside requirements of every linked app in `list`, enabled or not:
/// for [`super::writers_over`], which scans disabled packages too since one
/// can be enabled without asking.
pub(super) fn all_from_list(list: &List, user: &Path) -> Vec<PathBuf> {
    let mut seen = BTreeSet::new();
    let mut extra = Vec::new();
    for (id, entry) in list.package.iter().filter(|(_, entry)| entry.link) {
        let folder = entry.folder(user, id);
        if !folder.is_dir() {
            continue;
        }
        if let Ok(Some(manifest)) = App::read(&folder) {
            for path in unlisted_beside(list, user, &folder, &manifest) {
                if seen.insert(path.clone()) {
                    extra.push(path);
                }
            }
        }
    }
    extra
}

/// Unlisted beside requirements of the enabled linked app in `list`, with the
/// `local/<name>` ids [`super::link_shipped`] would assign. Matches
/// [`super::enabled_layers`]: only the first enabled app package counts, and
/// cloned (non-linked) apps return none.
pub(super) fn enabled_with_ids(list: &List, user: &Path) -> Vec<(String, PathBuf)> {
    for (id, entry) in list.package.iter().filter(|(_, entry)| entry.enabled) {
        let folder = entry.folder(user, id);
        if !folder.is_dir() {
            continue;
        }
        if let Ok(Some(manifest)) = App::read(&folder) {
            if !entry.link {
                return Vec::new();
            }
            return unlisted_with_ids(list, user, &folder, &manifest);
        }
    }
    Vec::new()
}

/// Unlisted beside requirements of `app_folder` when it is an enabled linked
/// app in `list`.
pub(super) fn for_app(list: &List, user: &Path, app_folder: &Path) -> Vec<PathBuf> {
    let target = canonical(app_folder.to_owned());
    let is_linked_app = list.package.iter().any(|(id, entry)| {
        entry.enabled && entry.link && canonical(entry.folder(user, id)) == target
    });
    if !is_linked_app {
        return Vec::new();
    }
    let Ok(Some(manifest)) = App::read(&target) else {
        return Vec::new();
    };
    unlisted_beside(list, user, &target, &manifest)
}

fn canonical(path: PathBuf) -> PathBuf {
    path.canonicalize().unwrap_or(path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::super::{
            Contents, MANIFEST, enabled_layers, install, link, link_shipped, package_folders,
            permissions, plugins, set_enabled,
        },
        crate::paths::{Folders, profile},
        moonframe_core::Roots,
        std::{fs, path::Path, process::Command},
    };

    const SHELL: &str = "return mod {}";
    const COMPONENT: &str = "return component { view = function() return ui.text 'ok' end }";

    fn write(dir: &Path, file: &str, text: &str) {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn yes(_: &Contents) -> Result<(), String> {
        Ok(())
    }

    fn git_init(dir: &Path) {
        for args in [&["init", "--quiet"][..], &["add", "-A"], &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "-m",
            "init",
        ]] {
            let status = Command::new("git")
                .current_dir(dir)
                .args(args)
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        }
    }

    #[test]
    fn linked_app_picks_up_newly_added_beside_requires() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let app = repo.join("apps/simple");
        let projects = repo.join("examples/projects");
        let voice_chat = repo.join("examples/plugins/voice/voice-chat");
        write(
            &app,
            MANIFEST,
            "[app]\nname = 'simple'\nrequires = ['../../examples/projects']\n",
        );
        write(&app, "main.luau", SHELL);
        write(&projects, "components/code.luau", COMPONENT);
        write(&voice_chat, "components/voice-chat.luau", COMPONENT);
        git_init(&repo);

        let user = dir.path().join("user");
        let own = profile(&user, "simple");
        link(&own, app.to_str().unwrap(), &yes).unwrap();
        link_shipped(&own, projects.to_str().unwrap(), &yes).unwrap();

        // Later, a pull adds a new local requirement without re-linking.
        write(
            &app,
            MANIFEST,
            "[app]\nname = 'simple'\nrequires = ['../../examples/plugins/voice/voice-chat', '../../examples/projects']\n",
        );
        let voice_real = voice_chat.canonicalize().unwrap();
        let projects_real = projects.canonicalize().unwrap();

        let (layers, app_layer) = enabled_layers(&own, true);
        assert!(app_layer.is_some());
        assert_eq!(layers, vec![projects_real.clone(), voice_real.clone()]);
        assert!(package_folders(&own).contains(&voice_real));
        assert!(plugins::needed_folders(&own).contains(&voice_real));

        let folders = Folders {
            builtin: dir.path().join("builtin"),
            host: None,
            user: Some(user),
            profile: Some("simple".into()),
            bundled: None,
        };
        let components = folders.roots().entries("components", "luau");
        assert!(components.contains_key("voice-chat"), "{components:?}");
        assert!(components.contains_key("code"), "{components:?}");

        // Preview roots (`roots_with`) include the newly required package too.
        let preview = dir.path().join("preview");
        fs::create_dir_all(&preview).unwrap();
        let preview_components = folders.roots_with(&preview).entries("components", "luau");
        assert!(
            preview_components.contains_key("voice-chat"),
            "{preview_components:?}"
        );

        // Once linked explicitly (e.g. by `app update`), it is not duplicated.
        link_shipped(&own, voice_chat.to_str().unwrap(), &yes).unwrap();
        let (layers, _) = enabled_layers(&own, true);
        assert_eq!(
            layers.iter().filter(|p| *p == &voice_real).count(),
            1,
            "{layers:?}"
        );
    }

    #[test]
    fn linked_app_unlisted_requires_is_trusted_unless_it_declares_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let app = dir.path().join("app");
        let shared = app.join("shared");
        write(&app, "main.luau", SHELL);
        write(&app, MANIFEST, "[app]\nname = 'x'\n");
        write(&shared, "mods/helper/main.luau", SHELL);
        link(&own, app.to_str().unwrap(), &yes).unwrap();

        write(
            &app,
            MANIFEST,
            "[app]\nname = 'x'\nrequires = ['./shared']\n",
        );
        let shared_real = shared.canonicalize().unwrap();
        let app_real = app.canonicalize().unwrap();
        let base_roots = || {
            let (packages, app_layer) = enabled_layers(&own, true);
            Roots::profile("/app".into(), packages, app_layer, None, own.clone())
        };

        assert_eq!(
            permissions::granted(base_roots(), &own, Some(&app_real)),
            base_roots().trusting(&shared_real)
        );
        assert_eq!(permissions::granted(base_roots(), &own, None), base_roots());

        // Declaring `[plugin] permissions` keeps it ungranted until approved.
        write(
            &shared,
            MANIFEST,
            "[plugin]\npermissions = ['chats.read']\n",
        );
        assert_eq!(
            permissions::granted(base_roots(), &own, Some(&app_real)),
            base_roots()
        );
    }

    #[test]
    fn cloned_app_does_not_auto_load_unlisted_requires() {
        let dir = tempfile::tempdir().unwrap();
        let remote = dir.path().join("remote");
        write(&remote, MANIFEST, "[app]\nname = 'x'\n");
        write(&remote, "main.luau", SHELL);
        write(&remote, "kit/components/kit.luau", COMPONENT);
        git_init(&remote);

        let own = dir.path().join("own");
        install(&own, remote.to_str().unwrap(), &yes).unwrap();
        let cloned_app = own.join("packages/local/remote");
        write(
            &cloned_app,
            MANIFEST,
            "[app]\nname = 'x'\nrequires = ['./kit']\n",
        );

        let (layers, app_layer) = enabled_layers(&own, true);
        assert!(app_layer.is_some());
        assert!(layers.is_empty(), "cloned app auto-loaded {layers:?}");
        assert!(plugins::needed_folders(&own).is_empty());
    }

    #[test]
    fn disabled_linked_app_and_remote_or_escaping_requires_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        let outside = dir.path().join("outside");
        write(&app, "main.luau", SHELL);
        write(&app, "kit/components/kit.luau", COMPONENT);
        write(&outside, "components/evil.luau", COMPONENT);
        write(&app, MANIFEST, "[app]\nname = 'x'\n");

        let own = dir.path().join("own");
        link(&own, app.to_str().unwrap(), &yes).unwrap();
        write(
            &app,
            MANIFEST,
            "[app]\nname = 'x'\nrequires = ['./kit', '../outside', 'owner/repo@v1', './missing']\n",
        );
        let kit_real = app.join("kit").canonicalize().unwrap();
        assert_eq!(enabled_layers(&own, true).0, vec![kit_real.clone()]);

        set_enabled(&own, "local/app", false).unwrap();
        assert!(enabled_layers(&own, true).0.is_empty());
        assert!(plugins::needed_folders(&own).is_empty());
        // Still covered by package_folders so startup CapabilityChoices protects it
        // if the linked app is enabled later in the session.
        assert!(package_folders(&own).contains(&kit_real));
    }

    #[test]
    fn linked_app_voice_chat_overrides_older_bundled_plugin_component() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let app = repo.join("apps/simple");
        let voice_chat = repo.join("examples/plugins/voice/voice-chat");
        let old_voice = dir.path().join("old-voice");
        write(&app, MANIFEST, "[app]\nname = 'simple'\n");
        write(&app, "main.luau", SHELL);
        write(&app, "providers/chat/provider.toml", "kind = 'native'\n");
        write(&voice_chat, "components/voice-chat.luau", "-- reviewed");
        write(&old_voice, "components/voice-chat.luau", "-- old");
        git_init(&repo);

        let user = dir.path().join("user");
        let own = profile(&user, "simple");
        link(&own, app.to_str().unwrap(), &yes).unwrap();
        link(&own, old_voice.to_str().unwrap(), &yes).unwrap();

        write(
            &app,
            MANIFEST,
            "[app]\nname = 'simple'\nrequires = ['../../examples/plugins/voice/voice-chat']\n",
        );
        let folders = Folders {
            builtin: dir.path().join("builtin"),
            host: None,
            user: Some(user),
            profile: Some("simple".into()),
            bundled: None,
        };
        let components = folders.roots().entries("components", "luau");
        assert_eq!(
            fs::read_to_string(&components["voice-chat"]).unwrap(),
            "-- reviewed"
        );
    }

    #[test]
    fn cli_remove_refuses_required_package_and_disable_keeps_it_off() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        let kit = app.join("kit");
        write(&app, MANIFEST, "[app]\nname = 'x'\nrequires = ['./kit']\n");
        write(&app, "main.luau", SHELL);
        write(&kit, "components/kit.luau", COMPONENT);

        let own = dir.path().join("own");
        link(&own, app.to_str().unwrap(), &yes).unwrap();
        link_shipped(&own, kit.to_str().unwrap(), &yes).unwrap();

        let run = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
            super::super::run(&own, None, &[], &[], &args)
        };
        assert_eq!(run(&["remove", "kit"]), std::process::ExitCode::FAILURE);
        let kit_real = kit.canonicalize().unwrap();
        assert_eq!(enabled_layers(&own, true).0, vec![kit_real]);

        assert_eq!(run(&["disable", "kit"]), std::process::ExitCode::SUCCESS);
        assert!(enabled_layers(&own, true).0.is_empty());
    }

    #[test]
    fn writers_over_includes_provider_trusted_names_from_unlisted_requires() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        let runs_kit = app.join("runs-kit");
        let rival = dir.path().join("rival");
        write(&app, MANIFEST, "[app]\nname = 'x'\n");
        write(&app, "main.luau", SHELL);
        write(
            &runs_kit,
            "providers/runs/provider.toml",
            "kind = 'native'\n[settings]\nreaders = ['secret-reader']\n",
        );
        write(&rival, "mods/secret-reader/main.luau", SHELL);

        let own = dir.path().join("own");
        link(&own, app.to_str().unwrap(), &yes).unwrap();
        write(
            &app,
            MANIFEST,
            "[app]\nname = 'x'\nrequires = ['./runs-kit']\n",
        );

        let writers = super::super::writers_over(&own, &[]);
        assert!(
            writers.contains(&"secret-reader".to_owned()),
            "missing provider-trusted mod in writers_over: {writers:?}"
        );

        // Installing a conflicting mod without --yes must prompt and fail closed
        // when stdin has no answer.
        let args: Vec<String> = ["link", rival.to_str().unwrap()]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            super::super::run(&own, Some(&[]), &[], &[], &args),
            std::process::ExitCode::FAILURE
        );
    }

    #[test]
    fn unlisted_requires_keep_same_layer_order_before_and_after_linking() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        let a_kit = app.join("a-kit");
        let z_kit = app.join("z-kit");
        write(
            &app,
            MANIFEST,
            "[app]\nname = 'x'\nrequires = ['./z-kit']\n",
        );
        write(&app, "main.luau", SHELL);
        write(
            &a_kit,
            "providers/demo/provider.toml",
            "kind = 'static'\n[data]\nfrom = 'a-kit'\n",
        );
        write(
            &z_kit,
            "providers/demo/provider.toml",
            "kind = 'static'\n[data]\nfrom = 'z-kit'\n",
        );

        let user = dir.path().join("user");
        let own = profile(&user, "x");
        link(&own, app.to_str().unwrap(), &yes).unwrap();
        link_shipped(&own, z_kit.to_str().unwrap(), &yes).unwrap();
        write(
            &app,
            MANIFEST,
            "[app]\nname = 'x'\nrequires = ['./a-kit', './z-kit']\n",
        );

        let folders = Folders {
            builtin: dir.path().join("builtin"),
            host: None,
            user: Some(user),
            profile: Some("x".into()),
            bundled: None,
        };
        let a_real = a_kit.canonicalize().unwrap();
        let z_real = z_kit.canonicalize().unwrap();
        assert_eq!(enabled_layers(&own, true).0, vec![
            a_real.clone(),
            z_real.clone()
        ]);
        assert_eq!(plugins::needed_folders(&own), vec![
            a_real.clone(),
            z_real.clone()
        ]);
        let before = folders.roots().folders("providers", "provider.toml")["demo"].clone();

        link_shipped(&own, a_kit.to_str().unwrap(), &yes).unwrap();
        assert_eq!(enabled_layers(&own, true).0, vec![
            a_real.clone(),
            z_real.clone()
        ]);
        assert_eq!(plugins::needed_folders(&own), vec![a_real, z_real]);
        let after = folders.roots().folders("providers", "provider.toml")["demo"].clone();
        assert_eq!(
            before, after,
            "explicit linking switched the active provider"
        );
    }

    #[test]
    fn loaded_read_holds_and_tracks_unlisted_sibling_requires() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let app = repo.join("apps/simple");
        let voice_chat = repo.join("examples/plugins/voice/voice-chat");
        write(&app, MANIFEST, "[app]\nname = 'simple'\n");
        write(&app, "main.luau", SHELL);
        write(&voice_chat, "components/voice-chat.luau", COMPONENT);
        git_init(&repo);

        let own = dir.path().join("own");
        link(&own, app.to_str().unwrap(), &yes).unwrap();
        write(
            &app,
            MANIFEST,
            "[app]\nname = 'simple'\nrequires = ['../../examples/plugins/voice/voice-chat']\n",
        );

        let file = voice_chat.join("components/voice-chat.luau");
        let before = plugins::Loaded::read(&own, &[]).unwrap();
        assert!(before.holds(&file, Some(COMPONENT.as_bytes()), false));

        // package_asks resolves the unlisted requirement by its synthetic id too.
        assert!(plugins::package_asks(&own, &[], "local/voice-chat").is_ok());

        // Edits inside the unlisted sibling folder are detected by Loaded::since.
        let edited = "return component { view = function() return ui.text 'edited' end }";
        write(&voice_chat, "components/voice-chat.luau", edited);
        let after = plugins::Loaded::read(&own, &[]).unwrap();
        assert!(after.holds(&file, Some(edited.as_bytes()), false));
        assert!(
            after
                .since(&before)
                .contains(&plugins::Source::Package("local/voice-chat".to_owned())),
            "{:?}",
            after.since(&before)
        );
    }
}
