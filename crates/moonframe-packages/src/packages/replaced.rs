//! The components of the app a package may replace, by the user's yes. A
//! component runs as the mod that draws it, the shell included, so one a
//! package brings is used in place of the app's only where the user agreed
//! to that name for that package. The answers are kept in the folder the
//! package goes in (`replaces.toml`); without one, the app's own is used,
//! also when a later version of the app brings a name the package had
//! first.
//!
//! So it is with a mod an app's provider trusts only as the shell mounts it
//! ([`MOUNTED`]), kept as `mods/<name>`: packages with one were installed
//! before anybody was asked about it.

use {
    super::{Contents, DRAWN, List, MOUNTED, mounted},
    moonframe_core::{Replaces, Roots},
    serde::{Deserialize, Serialize},
    std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        io::ErrorKind,
        path::{Path, PathBuf},
    },
};

/// Where the answers are, in the user's folder or a profile's.
pub const REPLACES_FILE: &str = "replaces.toml";

/// Component names, and mods as `mods/<name>`, by where the package is ([`moonframe_providers::place`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Answers {
    #[serde(default)]
    replaces: BTreeMap<String, BTreeSet<String>>,
}

impl Answers {
    pub(super) fn read(user: &Path) -> Result<Self, String> {
        let path = user.join(REPLACES_FILE);
        match fs::read_to_string(&path) {
            Ok(text) => {
                toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))
            },
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }

    pub(super) fn write(&self, user: &Path) -> Result<(), String> {
        let path = user.join(REPLACES_FILE);
        let failed = |error: std::io::Error| format!("{}: {error}", path.display());
        let text = toml::to_string(self).map_err(|error| error.to_string())?;
        fs::create_dir_all(user).map_err(failed)?;
        // Written beside it first, so the app never reads half of it.
        let written = user.join(format!(".{REPLACES_FILE}-{}", std::process::id()));
        fs::write(&written, text)
            .and_then(|()| fs::rename(&written, &path))
            .map_err(failed)
    }
}

/// How the answers have a mod.
const MODS: &str = "mods/";

/// The components of `part` that replace one the app draws, or one a
/// provider trusts, as [`super::writers_over`] lists them, and its mods that
/// are [`MOUNTED`].
fn replacing(part: &Contents, writers: &[String]) -> BTreeSet<String> {
    let listed: BTreeSet<&str> = writers
        .iter()
        .filter_map(|name| {
            name.strip_prefix(DRAWN)
                .or_else(|| name.strip_prefix("components/"))
        })
        .collect();
    let components = part.components().filter(|name| listed.contains(name));
    let mounted = writers.iter().filter_map(|name| name.strip_prefix(MOUNTED));
    let mods = mounted.filter(|name| part.mods.iter().any(|own| own == name));
    components
        .map(str::to_owned)
        .chain(mods.map(|name| format!("{MODS}{name}")))
        .collect()
}

/// Keeps that the user agreed to all `contents` replaces, and to no more.
pub(super) fn keep(contents: &Contents, user: &Path, writers: &[String]) -> Result<(), String> {
    let mut answers = Answers::read(user)?;
    let before = answers.clone();
    let mut changed = false;
    for (_, part) in contents.parts() {
        let place = moonframe_providers::place(user, &part.at);
        let names = replacing(part, writers);
        let before = if names.is_empty() {
            answers.replaces.remove(&place)
        } else {
            answers.replaces.insert(place.clone(), names)
        };
        changed |= before.as_ref() != answers.replaces.get(&place);
    }
    if changed {
        if let Some(pending) = &contents.pending {
            return pending
                .replacements
                .set(crate::packages::consent::Change::new(user, before, answers))
                .map_err(|_| "already approved replacements".into());
        }
        answers.write(user)?;
    }
    Ok(())
}

/// What `contents`, installed already, replaces without the user's yes: the
/// app brought the name since, or a linked folder did.
pub(super) fn unasked(
    contents: &Contents,
    user: &Path,
    writers: &[String],
) -> Result<Vec<String>, String> {
    let answers = Answers::read(user)?;
    Ok(contents
        .parts()
        .flat_map(|(_, part)| {
            let place = moonframe_providers::place(user, &part.at);
            let agreed = answers.replaces.get(&place).cloned().unwrap_or_default();
            replacing(part, writers)
                .into_iter()
                .filter(move |name| !agreed.contains(name))
        })
        .collect())
}

/// `roots` with each of the package folders `packages`, installed in
/// `user`, replacing the components and mods the user agreed to. Answers that
/// can't be read allow none. `shipped` are the app's folders, as
/// [`super::writers_over`] takes them.
pub(crate) fn allow(
    mut roots: Roots,
    user: &Path,
    packages: &[PathBuf],
    shipped: &[PathBuf],
) -> Roots {
    if packages.is_empty() {
        return roots;
    }
    let mut trusted: BTreeSet<String> = shipped.iter().flat_map(|app| mounted(app)).collect();
    // An app installed here is one of its packages.
    for (id, entry) in List::read(user).unwrap_or_default().package {
        let folder = entry.folder(user, &id);
        if matches!(super::App::read(&folder), Ok(Some(_))) {
            trusted.extend(mounted(&folder));
        }
    }
    let mut answers = Answers::read(user)
        .inspect_err(|problem| tracing::warn!("the app's own components are used: {problem}"))
        .unwrap_or_default();
    for folder in packages {
        let place = moonframe_providers::place(user, folder);
        let names = answers.replaces.remove(&place).unwrap_or_default();
        let asked = |name: &String| names.contains(&format!("{MODS}{name}"));
        let withheld = trusted.iter().filter(|name| !asked(name)).cloned();
        roots = roots
            .withholding(folder, &withheld.collect())
            .replacing(folder, &Replaces::These(names));
    }
    roots
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{super::*, *},
        crate::paths::Folders,
    };

    /// An app folder and a package, `looks`, in a folder of the user's.
    struct Rig {
        dir: tempfile::TempDir,
        folders: Folders,
    }

    impl Rig {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let rig = Self {
                folders: Folders {
                    builtin: dir.path().join("app"),
                    host: None,
                    user: Some(dir.path().join("user")),
                    profile: None,
                    bundled: None,
                },
                dir,
            };
            fs::create_dir_all(rig.user()).unwrap();
            rig.component("app", "dialog");
            rig.component("looks", "dialog");
            rig.component("looks", "own-card");
            rig
        }

        fn user(&self) -> PathBuf {
            self.dir.path().join("user")
        }

        fn component(&self, folder: &str, name: &str) {
            let components = self.dir.path().join(folder).join("components");
            fs::create_dir_all(&components).unwrap();
            fs::write(components.join(format!("{name}.luau")), folder).unwrap();
        }

        fn run(&self, yes: bool, args: &[&str]) {
            let args = args.iter().map(|arg| (*arg).to_owned());
            let args: Vec<String> = args.chain(yes.then(|| "--yes".to_owned())).collect();
            let _ = run(&self.user(), Some(&self.folders.shipped()), &[], &[], &args);
        }

        /// The folder whose component `name` the app draws.
        fn draws(&self, name: &str) -> String {
            let found = self.folders.roots().entries("components", "luau");
            fs::read_to_string(&found[name]).unwrap()
        }
    }

    /// The hole this closes: a name the app has not yet asks nothing, and an
    /// update of the app that brings it must not hand over the app's rights.
    #[test]
    fn a_name_the_app_brings_later_stays_the_apps() {
        let rig = Rig::new();
        let looks = rig.dir.path().join("looks");
        rig.run(true, &["link", looks.to_str().unwrap()]);
        assert_eq!(rig.draws("dialog"), "looks", "agreed to with --yes");
        assert_eq!(rig.draws("own-card"), "looks");
        rig.component("app", "own-card");
        assert_eq!(rig.draws("own-card"), "app");
        // An update names it; nobody says yes here, so it stays.
        rig.run(false, &["update"]);
        assert_eq!(rig.draws("own-card"), "app");
        assert_eq!(rig.draws("dialog"), "looks");
        rig.run(true, &["update"]);
        assert_eq!(rig.draws("own-card"), "looks");
    }

    #[test]
    fn without_a_readable_yes_the_apps_own_is_used() {
        let rig = Rig::new();
        let looks = rig.dir.path().join("looks");
        // As one installed before the answers were kept.
        link(&rig.user(), looks.to_str().unwrap(), &|_| Ok(())).unwrap();
        assert_eq!(rig.draws("dialog"), "app");
        rig.run(true, &["update"]);
        assert_eq!(rig.draws("dialog"), "looks");
        fs::write(rig.user().join(REPLACES_FILE), "not = [toml").unwrap();
        assert_eq!(rig.draws("dialog"), "app");
        // The user's own folder needs no yes.
        rig.component("user", "dialog");
        assert_eq!(rig.draws("dialog"), "user");
    }

    /// The app's provider trusts `agents` as its shell mounts it: a package
    /// installed before it did, whose own nobody asked about, brings none.
    #[test]
    fn a_mod_the_app_trusts_later_stays_the_apps() {
        let rig = Rig::new();
        let write = |path: &str, text: &str| {
            let path = rig.dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let draws = |name: &str| {
            let found = rig.folders.roots().folders("mods", "main.luau");
            fs::read_to_string(found[name].join("main.luau")).unwrap()
        };
        for name in ["agents", "own"] {
            write(&format!("looks/mods/{name}/main.luau"), "looks");
        }
        let looks = rig.dir.path().join("looks");
        rig.run(true, &["link", looks.to_str().unwrap()]);
        assert_eq!(draws("agents"), "looks");
        write("app/mods/agents/main.luau", "app");
        write(
            "app/providers/runs/provider.toml",
            "kind = 'native'\n[settings]\nreaders = ['agents#shown', 'own', 'own#shown']\n",
        );
        assert_eq!(draws("agents"), "app");
        assert_eq!(draws("own"), "looks", "asked about by its own name");
        rig.run(false, &["update"]);
        assert_eq!(draws("agents"), "app");
        rig.run(true, &["update"]);
        assert_eq!(draws("agents"), "looks");
    }

    /// Simple trusts Agent Talk by name, a mod it has none of: the plugin the
    /// user turned on, which asks for that, still brings it.
    #[test]
    fn a_plugin_the_user_turned_on_brings_the_mod_the_app_trusts() {
        let mut rig = Rig::new();
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        rig.folders.host = Some(AppLayer {
            path: repository.join("apps/simple"),
            keep: Vec::new(),
        });
        let shipped = rig.folders.shipped();
        assert!(
            shipped
                .iter()
                .any(|app| mounted(app).contains("agent-talk"))
        );
        let brings = || {
            let found = rig.folders.roots().folders("mods", "main.luau");
            found.contains_key("agent-talk")
        };
        assert!(!brings());
        let plugin = repository.join("examples/plugins/agent-talk");
        let listings = plugins::bundled(&[plugin]);
        plugins::install(&rig.user(), &shipped, &listings[0], &|asks| {
            !asks.is_empty()
        })
        .unwrap();
        assert!(brings());
        fs::remove_file(rig.user().join(REPLACES_FILE)).unwrap();
        assert!(!brings(), "not without the user's yes");
    }

    /// Another package later at the same place has none of its answers.
    #[test]
    fn an_answer_is_for_the_package_it_was_given() {
        let rig = Rig::new();
        let looks = rig.dir.path().join("looks");
        rig.run(true, &["link", looks.to_str().unwrap()]);
        rig.run(true, &["remove", "looks"]);
        rig.run(false, &["link", looks.to_str().unwrap()]);
        assert!(List::read(&rig.user()).unwrap().package.is_empty());
        fs::remove_file(looks.join("components/dialog.luau")).unwrap();
        rig.run(false, &["link", looks.to_str().unwrap()]);
        rig.component("looks", "dialog");
        assert_eq!(rig.draws("dialog"), "app");
    }
}
