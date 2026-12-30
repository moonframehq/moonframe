//! Plugins an app ships turned on (`[app] plugins_on`): they run where they
//! ship, so they change with the app and nothing is copied, installed or
//! asked: they are reviewed with the app that names them. They go over the
//! user's packages, so none takes the place of a mod of theirs. Only that the user turned one off
//! is kept, as an entry of `packages.toml` without a copy.

use {
    super::{
        super::{Contents, Entry, List, unasked},
        OwnIcon, Plugin, alone,
    },
    std::path::{Path, PathBuf},
};

/// The id of the shipped plugin in `folder`: as if it were installed.
pub(crate) fn id(folder: &Path) -> Option<String> {
    let name = folder.file_name()?.to_str()?;
    Some(format!("bundled/{name}"))
}

/// Whether the one in `folder` runs from there: not where the user turned it
/// off, nor where they have a copy of their own.
fn runs(list: &List, own: &Path, folder: &Path) -> bool {
    let Some(id) = id(folder) else {
        return false;
    };
    list.package
        .get(&id)
        .is_none_or(|entry| entry.enabled && !entry.folder(own, &id).is_dir())
}

/// Those of `shipped` that run, in the app whose own folder is `own`. All
/// do with `--no-user`; none where the list of packages can't be read, as
/// it may say that one is off.
pub(crate) fn layers(own: Option<&Path>, shipped: Vec<PathBuf>) -> Vec<PathBuf> {
    let Some(own) = own.filter(|_| !shipped.is_empty()) else {
        return shipped;
    };
    let Ok(list) = List::read(own) else {
        return Vec::new();
    };
    shipped
        .into_iter()
        .filter(|folder| runs(&list, own, folder))
        .collect()
}

/// [`super::installed`], with those of `shipped` the user has no copy of.
pub fn installed_with(own: &Path, shipped: &[PathBuf]) -> Result<Vec<Plugin>, String> {
    let list = List::read(own)?;
    let mut plugins = super::installed(own)?;
    let unasked = unasked::read_or_none(own);
    for folder in shipped {
        let Some(id) = id(folder) else {
            continue;
        };
        if plugins.iter().any(|plugin| plugin.id == id) {
            continue;
        }
        let name = super::package_name(&id).to_owned();
        let contents = Contents::read_bundled(folder, &name);
        plugins.push(Plugin {
            enabled: runs(&list, own, folder),
            link: false,
            needed: false,
            shipped_on: true,
            unasked: unasked.contains(&id),
            folder: folder.clone(),
            icon: OwnIcon::read(folder).unwrap_or_default(),
            mods: (contents.as_ref())
                .map(|contents| contents.mods.clone())
                .unwrap_or_default(),
            problem: contents.err(),
            id,
            name,
        });
    }
    plugins.sort_by_key(|plugin| plugin.name.to_lowercase());
    Ok(plugins)
}

/// The one of `shipped` that `query`, its id or name, means, unless the user
/// has a copy of it or another package goes by that name.
pub(crate) fn named(own: &Path, shipped: &[PathBuf], query: &str) -> Option<String> {
    let list = List::read(own).ok()?;
    let id = shipped
        .iter()
        .filter_map(|folder| id(folder))
        .find(|id| id == query || super::package_name(id) == query)?;
    let other = list.find(query).is_ok_and(|found| found != id);
    let copied = own.join(super::super::DIR).join(&id).is_dir();
    (!other && !copied).then_some(id)
}

/// Turns the shipped plugin `id` on or off, keeping only that it is off.
pub(crate) fn turn(own: &Path, id: &str, enabled: bool) -> Result<(), String> {
    alone(own, || {
        let mut list = List::read(own)?;
        if enabled {
            list.package.remove(id);
        } else {
            list.package.insert(id.to_owned(), Entry {
                url: super::package_name(id).to_owned(),
                reference: None,
                link: false,
                bundled: true,
                enabled: false,
            });
        }
        list.write(own)
    })
}

/// [`super::set_enabled`], for one of `shipped` too.
pub fn set_enabled_with(
    own: &Path,
    shipped: &[PathBuf],
    id: &str,
    enabled: bool,
) -> Result<(), String> {
    match named(own, shipped, id) {
        Some(id) => turn(own, &id, enabled),
        None => super::set_enabled(own, id, enabled),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, crate::packages, std::fs};

    fn shipped(dir: &Path) -> Vec<PathBuf> {
        let folder = dir.join("app/plugins/brain");
        fs::create_dir_all(folder.join("mods/brain")).unwrap();
        fs::write(folder.join("mods/brain/main.luau"), "return mod {}").unwrap();
        vec![folder]
    }

    #[test]
    fn one_runs_where_it_ships_until_turned_off() {
        let dir = tempfile::tempdir().unwrap();
        let (own, shipped) = (dir.path().join("own"), shipped(dir.path()));
        assert_eq!(layers(Some(&own), shipped.clone()), shipped);
        assert_eq!(layers(None, shipped.clone()), shipped);
        assert!(!own.exists(), "nothing is written for one that is on");
        let shown = installed_with(&own, &shipped).unwrap();
        assert!(shown[0].enabled && shown[0].shipped_on);
        assert_eq!(shown[0].mods, ["brain"]);

        set_enabled_with(&own, &shipped, "bundled/brain", false).unwrap();
        assert!(layers(Some(&own), shipped.clone()).is_empty());
        assert!(!installed_with(&own, &shipped).unwrap()[0].enabled);
        // It is no package, for one that updates or lists those.
        assert!(packages::installed(&own).unwrap().is_empty());
        let updated = packages::update(&own, None, &shipped, &|_| Ok(())).unwrap();
        assert!(updated.is_empty(), "off, it is not copied: {updated:?}");
        let named = packages::update(&own, Some("brain"), &shipped, &|_| Ok(()));
        assert!(named.unwrap_err().contains("comes with the app"));
        assert!(!own.join("packages/bundled/brain").exists());
        assert!(packages::enabled_layers(&own, true).0.is_empty());

        set_enabled_with(&own, &shipped, "brain", true).unwrap();
        assert_eq!(layers(Some(&own), shipped.clone()), shipped);
    }

    #[test]
    fn a_copy_of_the_user_s_runs_in_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let (own, shipped) = (dir.path().join("own"), shipped(dir.path()));
        let listing = super::super::bundled(&shipped).remove(0);
        super::super::install(&own, &[], &listing, &|_| true).unwrap();
        assert!(layers(Some(&own), shipped.clone()).is_empty());
        let shown = installed_with(&own, &shipped).unwrap();
        assert!(shown.len() == 1 && !shown[0].shipped_on);
        assert_eq!(named(&own, &shipped, "brain"), None);
    }

    #[test]
    fn one_no_longer_on_by_default_can_be_installed_though_it_was_turned_off() {
        let dir = tempfile::tempdir().unwrap();
        let (own, shipped) = (dir.path().join("own"), shipped(dir.path()));
        turn(&own, "bundled/brain", false).unwrap();
        let listing = super::super::bundled(&shipped).remove(0);
        super::super::install(&own, &[], &listing, &|_| true).unwrap();
        assert!(packages::installed(&own).unwrap()[0].enabled);
    }

    #[test]
    fn an_unreadable_list_leaves_them_out() {
        let dir = tempfile::tempdir().unwrap();
        let (own, shipped) = (dir.path().join("own"), shipped(dir.path()));
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join(packages::FILE), "not toml [").unwrap();
        assert!(layers(Some(&own), shipped).is_empty());
    }

    fn write(dir: &Path, file: &str, text: &str) {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// An app with two plugins, one of them on.
    fn app(dir: &Path) -> PathBuf {
        let app = dir.join("app");
        let manifest = "[app]\nname = 'mine'\nplugins = ['./plugins/brain', './plugins/extra']\n\
                        plugins_on = ['brain']\n";
        write(&app, "moonframe.toml", manifest);
        write(&app, "main.luau", "return mod {}");
        for name in ["brain", "extra"] {
            let provider = format!("plugins/{name}/providers/{name}/provider.toml");
            let command = format!("kind = 'process'\ncommand = ['{name}-runs']\n");
            write(&app, &provider, &command);
        }
        app
    }

    #[test]
    fn removing_a_copy_keeps_the_shipped_mod_and_the_apps_own_mod() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(dir.path());
        write(&app, "mods/in-app/main.luau", "return mod {}");
        write(&app, "plugins/brain/mods/brain/main.luau", "return mod {}");
        let user = dir.path().join("user");
        let own = crate::paths::profile(&user, "mine");
        packages::link(&own, app.to_str().unwrap(), &|_| Ok(())).unwrap();
        let folders = crate::paths::Folders {
            builtin: dir.path().join("toolbox"),
            host: None,
            user: Some(user),
            profile: Some("mine".into()),
            bundled: None,
        };
        let copy = shipped(&dir.path().join("copy"));
        for name in ["in-app", "only-here", "disabled"] {
            write(&copy[0], &format!("mods/{name}/main.luau"), "return mod {}");
        }
        let other = dir.path().join("other");
        write(&other, "mods/disabled/main.luau", "return mod {}");
        packages::link(&own, other.to_str().unwrap(), &|_| Ok(())).unwrap();
        packages::set_enabled(&own, "other", false).unwrap();
        let listing = super::super::bundled(&copy).remove(0);
        super::super::install(&own, &[], &listing, &|_| true).unwrap();
        let removal = super::super::Removal::new(&own, "brain").unwrap();
        super::super::remove(&own, "bundled/brain").unwrap();
        assert_eq!(removal.gone(&own, &folders).unwrap(), ["only-here"]);
    }

    #[test]
    fn a_bad_package_list_after_removal_never_means_all_mods_are_gone() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let folders = crate::paths::Folders {
            builtin: dir.path().join("builtin"),
            host: None,
            user: Some(own.clone()),
            profile: None,
            bundled: None,
        };
        let plugin = shipped(dir.path());
        packages::link(&own, plugin[0].to_str().unwrap(), &|_| Ok(())).unwrap();
        let removal = super::super::Removal::new(&own, "local/brain").unwrap();
        packages::remove(&own, "brain").unwrap();
        fs::write(own.join(packages::FILE), "broken [").unwrap();
        assert!(removal.gone(&own, &folders).is_err());
    }

    #[test]
    fn what_an_app_turns_on_is_reviewed_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let contents = Contents::read(&app(dir.path()), "mine").unwrap();
        let (runs, _) = contents.privileged(&[]);
        assert_eq!(
            runs.len(),
            1,
            "one still off is asked about later: {runs:?}"
        );
        assert!(runs[0].contains("brain-runs"), "{runs:?}");
    }

    #[test]
    fn no_package_takes_the_place_of_a_mod_that_ships_on() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(dir.path());
        let says =
            |who: &str| format!("return mod {{ view = function() return ui.text '{who}' end }}");
        write(&app, "plugins/brain/mods/brain/main.luau", &says("shipped"));
        let user = dir.path().join("user");
        let own = crate::paths::profile(&user, "mine");
        let theirs = dir.path().join("theirs");
        write(&theirs, "mods/brain/main.luau", &says("installed"));
        for folder in [&app, &theirs] {
            packages::link(&own, folder.to_str().unwrap(), &|_| Ok(())).unwrap();
        }
        let folders = crate::paths::Folders {
            builtin: dir.path().join("toolbox"),
            host: None,
            user: Some(user),
            profile: Some("mine".into()),
            bundled: None,
        };
        let shown = || {
            let workspace = moonframe_core::Workspace::open(folders.roots(), false);
            let problems = workspace.problems();
            format!("{:?} {problems:?}", workspace.slot("brain").unwrap().view())
        };
        assert!(shown().contains("shipped"), "{}", shown());
        // Turned off, it leaves the name to the one the user installed.
        turn(&own, "bundled/brain", false).unwrap();
        assert!(shown().contains("installed"), "{}", shown());
    }
}
