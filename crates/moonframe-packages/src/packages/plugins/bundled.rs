//! Optional plugins shipped inside an app (in its bundle or beside it in a
//! checkout): read into [`Listing`]s and installed by copying into the user's
//! packages folder, with the same capability/permission approval as any other
//! plugin.

use {
    super::{
        super::{
            Approve, Contents, DIR, Entry, List, consent, contents::Asking, manifest, replaced,
            writers_over,
        },
        Ask, DECLINED, Listing, Meets, NEWS, OwnIcon, TITLE, WORDS, alone, asks, fits,
        loaded::{Print, print},
    },
    moonframe_core::Miniature,
    sha2::{Digest as _, Sha256},
    std::{
        collections::BTreeSet,
        ffi::OsStr,
        fs, io,
        path::{Path, PathBuf},
    },
};

/// Reads shipped plugin folders into [`Listing`]s, sorted by title. One folder
/// that cannot be read or is an app is skipped with a warning.
pub fn bundled(folders: &[PathBuf]) -> Vec<Listing> {
    let mut found: Vec<Listing> = folders
        .iter()
        .filter_map(|folder| read_listing(folder))
        .collect();
    found.sort_by_key(|listing| listing.title.to_lowercase());
    found
}

/// What the plugin in `folder` says of itself.
pub(super) fn read_listing(folder: &Path) -> Option<Listing> {
    if !folder.is_dir() {
        return None;
    }
    let name = folder.file_name()?.to_str()?;
    if !manifest::valid_name(name) {
        tracing::warn!(
            "skipping shipped plugin with invalid name: {}",
            folder.display()
        );
        return None;
    }
    let meta = match manifest::listed(folder) {
        Ok(meta) => meta.unwrap_or_default(),
        Err(problem) => {
            tracing::warn!("skipping shipped plugin {}: {problem}", folder.display());
            return None;
        },
    };
    // An app package is never offered as a plugin.
    if matches!(manifest::App::read(folder), Ok(Some(_))) {
        return None;
    }
    let title = meta
        .title
        .filter(|text| fits(text, TITLE))
        .unwrap_or_else(|| title_case(name));
    // Held to what the reviewed list's words are.
    let description = meta
        .description
        .filter(|text| fits(text, WORDS))
        .unwrap_or_default();
    let access = meta.access.filter(|text| fits(text, WORDS));
    let icon = OwnIcon::read(folder)
        .inspect_err(|problem| tracing::warn!("{}: {problem}", folder.display()))
        .ok()
        .flatten();
    let miniature = meta.miniature.as_deref().and_then(|text| {
        serde_json::from_str::<Miniature>(text)
            .ok()
            .filter(Miniature::sound)
    });
    Some(Listing {
        version: meta.version,
        news: meta.news.filter(|text| fits(text, NEWS)),
        moonframe: meta.moonframe,
        permissions: meta.permissions,
        needs: meta.needs,
        ..Listing::from_bundled(
            name.to_owned(),
            folder.to_owned(),
            title,
            description,
            access,
            icon,
            miniature,
        )
    })
}

/// Copies a shipped plugin from `source` into `own/packages/bundled/<name>`,
/// asking the user if it requests any capabilities, permissions, or privileged
/// providers.
pub(super) fn install(
    own: &Path,
    shipped: &[PathBuf],
    name: &str,
    source: &Path,
    ask: &dyn Fn(Vec<Ask>) -> bool,
    meets: &Meets,
) -> Result<(), String> {
    alone(own, || {
        if !manifest::valid_name(name) {
            return Err(format!("`{name}` is not a plugin name"));
        }
        let id = format!("bundled/{name}");
        let mut list = List::read(own)?;
        if (list.package.get(&id)).is_some_and(|entry| !entry.only_off(own, &id)) {
            return Err(format!("{id} is already installed"));
        }
        let packages = own.join(DIR);
        let target = packages.join(&id);
        if target.exists() {
            return Err(format!(
                "{} already exists; move it away first",
                target.display()
            ));
        }
        let incoming = packages.join(format!(".incoming-{}", std::process::id()));
        let _ = fs::remove_dir_all(&incoming);
        fs::create_dir_all(&packages)
            .map_err(|error| format!("{}: {error}", packages.display()))?;
        let writers = writers_over(own, shipped);
        let installed = (|| {
            copy(source, &incoming)?;
            let mut contents = Contents::read_bundled(&incoming, name)?;
            contents.asking = Asking::Fresh;
            contents.placed(&target);
            if contents.app.is_some() {
                return Err("it is a whole app, not a plugin".to_owned());
            }
            let needed = asks(&contents, &writers);
            if !needed.is_empty() && !ask(needed) {
                return Err(DECLINED.to_owned());
            }
            meets.agree(own, &id, &contents)?;
            replaced::keep(&contents, own, &writers)?;
            consent::choose(&contents, own, true, &mut |_, _, _| Ok(true))?;
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("{}: {error}", parent.display()))?;
            }
            fs::rename(&incoming, &target)
                .map_err(|error| format!("{}: {error}", target.display()))?;
            Ok(())
        })();
        if let Err(problem) = installed {
            let _ = fs::remove_dir_all(&incoming);
            return Err(problem);
        }
        let noted = id.clone();
        list.package.insert(id, Entry {
            url: name.to_owned(),
            reference: None,
            link: false,
            bundled: true,
            enabled: true,
        });
        if let Err(problem) = list.write(own) {
            let _ = fs::remove_dir_all(&target);
            return Err(problem);
        }
        super::updates::installed(own, &noted, false);
        Ok(())
    })
}

/// Rewrites relative `path` dependencies in copied `providers/*/Cargo.toml`
/// manifests to canonical paths resolved against `source`, so a plugin copied
/// from a checkout (like Weather's `../../../../../crates/moonframe-provider`)
/// still builds from `own/packages/bundled/<name>`.
/// What the plugin in `source` is once copied, told by a copy of its own.
pub(super) fn copied(source: &Path) -> Result<Print, String> {
    let copy = tempfile::tempdir().map_err(|error| error.to_string())?;
    self::copy(source, copy.path())?;
    print(copy.path())
}

/// Copies the plugin in `source` to `to` as installing does, so a copy is
/// compared with what it would be.
pub(super) fn copy(source: &Path, to: &Path) -> Result<(), String> {
    copy_plugin(source, to)
        .map_err(|error| format!("cannot copy {}: {error}", source.display()))?;
    resolve_cargo_paths(source, to)
}

/// Whether the file at `path` may be run as a program.
#[cfg(unix)]
fn runs(path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::PermissionsExt as _;
    Ok(path.metadata()?.permissions().mode() & 0o111 != 0)
}

/// Nothing says so of a file here.
#[cfg(not(unix))]
fn runs(_: &Path) -> io::Result<bool> {
    Ok(false)
}

/// A digest of the files [`same`] compares of the plugin in `folder`, and of
/// which may be run.
pub(super) fn digest(folder: &Path) -> Result<String, String> {
    let failed = |error: io::Error| format!("{}: {error}", folder.display());
    let mut hasher = Sha256::new();
    for file in plugin_files(folder).map_err(failed)? {
        if file.file_name().is_some_and(|name| name == "Cargo.lock") {
            continue;
        }
        let path = folder.join(&file);
        let bytes = fs::read(&path).map_err(failed)?;
        for part in [file.as_os_str().as_encoded_bytes(), &bytes] {
            hasher.update((part.len() as u64).to_le_bytes());
            hasher.update(part);
        }
        hasher.update([u8::from(runs(&path).map_err(failed)?)]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn resolve_cargo_paths(source: &Path, copied: &Path) -> Result<(), String> {
    let Ok(providers) = fs::read_dir(copied.join("providers")) else {
        return Ok(());
    };
    for entry in providers.flatten() {
        let manifest = entry.path().join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        let source_dir = source.join("providers").join(entry.file_name());
        let text = fs::read_to_string(&manifest)
            .map_err(|error| format!("{}: {error}", manifest.display()))?;
        let mut table: toml::Table =
            toml::from_str(&text).map_err(|error| format!("{}: {error}", manifest.display()))?;
        if rewrite_dep_paths(&mut table, &source_dir) {
            let updated = toml::to_string(&table).map_err(|error| error.to_string())?;
            fs::write(&manifest, updated)
                .map_err(|error| format!("{}: {error}", manifest.display()))?;
        }
    }
    Ok(())
}

fn rewrite_dep_paths(table: &mut toml::Table, base: &Path) -> bool {
    let mut changed = false;
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(deps) = table.get_mut(section).and_then(toml::Value::as_table_mut) {
            changed |= rewrite_dep_table(deps, base);
        }
    }
    if let Some(targets) = table.get_mut("target").and_then(toml::Value::as_table_mut) {
        for (_, target) in targets.iter_mut() {
            if let Some(target) = target.as_table_mut() {
                changed |= rewrite_dep_paths(target, base);
            }
        }
    }
    changed
}

fn rewrite_dep_table(deps: &mut toml::Table, base: &Path) -> bool {
    let mut changed = false;
    for (_, dep) in deps.iter_mut() {
        let Some(dep) = dep.as_table_mut() else {
            continue;
        };
        let Some(rel) = dep.get("path").and_then(toml::Value::as_str) else {
            continue;
        };
        if Path::new(rel).is_absolute() {
            continue;
        }
        let resolved = base.join(rel);
        let canonical = resolved.canonicalize().unwrap_or(resolved);
        if let Some(path) = canonical.to_str() {
            dep.insert("path".to_owned(), toml::Value::String(path.to_owned()));
            changed = true;
        }
    }
    changed
}

/// Replaces the copy of the shipped plugin `name` at `folder` with the one in
/// `shipped`, once `approve` allows it; false, with nothing asked or changed,
/// where they are the same or the app ships it no longer.
pub(in super::super) fn refresh(
    folder: &Path,
    name: &str,
    shipped: &[PathBuf],
    approve: Approve,
) -> Result<bool, String> {
    let Some(source) = shipped
        .iter()
        .find(|source| source.file_name().is_some_and(|own| own == name))
    else {
        return Ok(false);
    };
    let failed = |error: io::Error| format!("{}: {error}", folder.display());
    // Beside the plugin's folder, which is a live layer: the new version
    // reaches it whole, and only once approved.
    let beside = |what: &str| folder.with_file_name(format!(".{what}-{}", std::process::id()));
    let (incoming, outgoing) = (beside("incoming"), beside("outgoing"));
    let _ = fs::remove_dir_all(&incoming);
    let _ = fs::remove_dir_all(&outgoing);
    let done = (|| {
        copy(source, &incoming)?;
        if folder.is_dir() && same(&incoming, folder).map_err(failed)? {
            return Ok(false);
        }
        let mut contents = Contents::read_bundled(&incoming, name)?;
        contents.placed(folder);
        if contents.app.is_some() {
            return Err(format!("{name} is now an app, not a plugin"));
        }
        contents.prepare(approve)?.apply(|| {
            let had = folder.is_dir();
            if had {
                fs::rename(folder, &outgoing).map_err(failed)?;
            }
            fs::rename(&incoming, folder).map_err(|error| {
                if had {
                    let _ = fs::rename(&outgoing, folder);
                }
                failed(error)
            })?;
            Ok(true)
        })
    })();
    let _ = fs::remove_dir_all(&incoming);
    if done.is_ok() {
        let _ = fs::remove_dir_all(&outgoing);
    }
    done
}

/// Whether the plugin at `copy` holds what the one at `source` does. The
/// lockfile a build wrote in the copy is no difference.
fn same(source: &Path, copy: &Path) -> io::Result<bool> {
    let (shipped, own) = (plugin_files(source)?, plugin_files(copy)?);
    if own.iter().any(|file| {
        !shipped.contains(file) && file.file_name().is_none_or(|name| name != "Cargo.lock")
    }) {
        return Ok(false);
    }
    for file in &shipped {
        if !own.contains(file) || fs::read(source.join(file))? != fs::read(copy.join(file))? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The files of the plugin at `folder` that [`copy_plugin`] copies, or
/// refuses, relative to it.
pub(super) fn plugin_files(folder: &Path) -> io::Result<BTreeSet<PathBuf>> {
    let mut found = BTreeSet::new();
    let mut within = vec![PathBuf::new()];
    while let Some(inside) = within.pop() {
        for entry in fs::read_dir(folder.join(&inside))? {
            let entry = entry?;
            if left_out(&entry.file_name()) {
                continue;
            }
            let path = inside.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                within.push(path);
            } else {
                found.insert(path);
            }
        }
    }
    Ok(found)
}

/// Whether a plugin's copy goes without `name`: git's, an agent's or a
/// build's.
fn left_out(name: &OsStr) -> bool {
    matches!(
        name.to_str(),
        Some(".claude" | ".git" | "target" | ".DS_Store" | ".moonframe-embedded")
    )
}

/// Copies a plugin folder without git/build artifacts, refusing symlinks.
fn copy_plugin(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if left_out(&name) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} is a symlink", entry.path().display()),
            ));
        }
        let dest = to.join(&name);
        if kind.is_dir() {
            copy_plugin(&entry.path(), &dest)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), dest)?;
        }
    }
    Ok(())
}

pub(in super::super) fn title_case(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::packages::{self, Updated, plugins},
        std::cell::RefCell,
    };

    fn write(root: &Path, relative: &str, body: &[u8]) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    #[test]
    fn bundled_plugins_install_and_support_prebuilt_wasm_with_consent() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let notes = dir.path().join("notes");
        write(
            &notes,
            "moonframe.toml",
            br#"[plugin]
title = "Notes"
description = "A scratchpad beside your work"
miniature = '{"mark":[{"icon":{"name":"file-text","ink":"muted-foreground"}}]}'
"#,
        );
        write(
            &notes,
            "mods/notes/main.luau",
            b"return mod { region = 'right', view = function() return ui.text 'hi' end }",
        );

        let weather = dir.path().join("weather");
        write(
            &weather,
            "moonframe.toml",
            br#"[plugin]
title = "Weather"
description = "Forecast"
access = "Web requests to Open-Meteo"
"#,
        );
        write(
            &weather,
            "mods/weather/main.luau",
            b"return mod { region = 'right', view = function() return ui.text 'sun' end }",
        );
        write(
            &weather,
            "providers/weather/provider.toml",
            b"kind = 'wasm'\ncapabilities = ['http']\n[http]\nhosts = ['api.open-meteo.com']\n",
        );
        write(
            &weather,
            "providers/weather/provider.wasm",
            b"\0asm\x01\0\0\0",
        );

        let listings = bundled(&[weather.clone(), notes.clone()]);
        assert_eq!(listings.len(), 2);
        assert_eq!(listings[0].id(), "bundled/notes");
        assert_eq!(listings[0].repository(), None);
        assert!(listings[0].is_bundled());
        assert!(listings[0].miniature.is_some());
        assert_eq!(listings[1].id(), "bundled/weather");
        assert_eq!(
            listings[1].access.as_deref(),
            Some("Web requests to Open-Meteo")
        );

        // Pure Luau bundled plugin installs without asking.
        plugins::install(&own, &[], &listings[0], &|asks| {
            panic!("should not ask for pure Luau: {asks:?}")
        })
        .unwrap();
        let installed = plugins::installed(&own).unwrap();
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].id, "bundled/notes");
        assert_eq!(installed[0].problem, None);

        // Prebuilt Wasm plugin asks only for its capabilities, not Cargo.
        let asked = RefCell::new(Vec::new());
        let declined = plugins::install(&own, &[], &listings[1], &|asks| {
            *asked.borrow_mut() = asks.iter().map(ToString::to_string).collect();
            false
        });
        assert_eq!(declined, Err(DECLINED.to_owned()));
        assert_eq!(*asked.borrow(), [
            "weather: web requests to api.open-meteo.com"
        ]);
        assert!(!own.join("packages/bundled/weather").exists());

        plugins::install(&own, &[], &listings[1], &|_| true).unwrap();
        let installed = plugins::installed(&own).unwrap();
        assert_eq!(installed.len(), 2);
        let weather_installed = installed
            .iter()
            .find(|p| p.id == "bundled/weather")
            .unwrap();
        assert_eq!(weather_installed.problem, None);
        assert!(
            own.join("packages/bundled/weather/providers/weather/provider.wasm")
                .is_file()
        );

        // `update` treats bundled plugins without calling git.
        let updated = packages::update(&own, None, &[], &|_| Ok(())).unwrap();
        assert!(
            updated
                .iter()
                .all(|(_, result)| matches!(result, Ok(Updated::Bundled))),
            "{updated:?}"
        );

        // Disable, re-enable, and remove cleanly.
        plugins::set_enabled(&own, "bundled/weather", false).unwrap();
        assert!(
            !plugins::installed(&own)
                .unwrap()
                .iter()
                .find(|p| p.id == "bundled/weather")
                .unwrap()
                .enabled
        );
        plugins::remove(&own, "bundled/weather").unwrap();
        assert!(!own.join("packages/bundled/weather").exists());
    }

    #[test]
    fn bundled_checkout_install_rewrites_relative_cargo_path_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let sdk = dir.path().join("crates/moonframe-provider");
        write(
            &sdk,
            "Cargo.toml",
            b"[package]\nname = 'moonframe-provider'\n",
        );
        let weather = dir.path().join("examples/plugins/rain");
        write(
            &weather,
            "mods/weather/main.luau",
            b"return mod { region = 'right', view = function() return ui.text 'sun' end }",
        );
        write(
            &weather,
            "providers/weather/provider.toml",
            b"kind = 'wasm'\n",
        );
        write(
            &weather,
            "providers/weather/Cargo.toml",
            b"[package]\nname = 'weather'\n\n[dependencies]\nmoonframe-provider = { path = '../../../../../crates/moonframe-provider' }\n",
        );

        let listing = bundled(&[weather]).pop().unwrap();
        plugins::install(&own, &[], &listing, &|_| true).unwrap();

        let copied =
            fs::read_to_string(own.join("packages/bundled/rain/providers/weather/Cargo.toml"))
                .unwrap();
        let parsed: toml::Table = toml::from_str(&copied).unwrap();
        let dep = parsed["dependencies"]["moonframe-provider"]["path"]
            .as_str()
            .unwrap();
        assert_eq!(Path::new(dep), sdk.canonicalize().unwrap());
    }

    #[test]
    fn an_update_replaces_a_plugin_with_the_one_the_app_ships_now() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let notes = dir.path().join("shipped/notes");
        let shipped = [notes.clone()];
        let shell =
            |says: &str| format!("return mod {{ view = function() return ui.text '{says}' end }}");
        write(&notes, "mods/notes/main.luau", shell("one").as_bytes());
        write(&notes, "mods/old/main.luau", shell("old").as_bytes());
        let listing = bundled(&shipped).pop().unwrap();
        plugins::install(&own, &[], &listing, &|_| true).unwrap();

        let copy = own.join("packages/bundled/notes");
        let main = copy.join("mods/notes/main.luau");
        let update = |approve: Approve| {
            let mut done = packages::update(&own, None, &shipped, approve).unwrap();
            done.pop().unwrap().1
        };
        // A build's lockfile in the copy is not a new version.
        write(&copy, "Cargo.lock", b"");
        assert_eq!(update(&|_| Ok(())), Ok(Updated::Bundled));
        assert!(copy.join("Cargo.lock").is_file());

        // Refused, it stays as it was; allowed, it is the new one, whole.
        write(&notes, "mods/notes/main.luau", shell("two").as_bytes());
        fs::remove_dir_all(notes.join("mods/old")).unwrap();
        assert_eq!(update(&|_| Err("no".to_owned())), Err("no".to_owned()));
        assert_eq!(fs::read_to_string(&main).unwrap(), shell("one"));
        assert_eq!(
            update(&|contents| {
                assert_eq!(contents.at, copy, "its answers stay its own");
                Ok(())
            }),
            Ok(Updated::Refreshed)
        );
        assert_eq!(fs::read_to_string(&main).unwrap(), shell("two"));
        assert!(!copy.join("mods/old").exists());
        assert_eq!(update(&|_| Ok(())), Ok(Updated::Bundled));
        let left = fs::read_dir(own.join("packages/bundled")).unwrap().count();
        assert_eq!(left, 1, "nothing left beside it");

        // One the app ships no longer keeps the copy there is.
        let done = packages::update(&own, None, &[], &|_| Ok(())).unwrap();
        assert_eq!(done[0].1, Ok(Updated::Bundled));
        assert!(main.is_file());
    }

    /// Installing makes a crate's relative paths absolute, as they would
    /// lead nowhere from the copy.
    #[test]
    fn an_update_keeps_the_paths_of_a_crate_from_a_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let weather = dir.path().join("shipped/weather");
        let shipped = [weather.clone()];
        write(dir.path(), "guest/Cargo.toml", b"");
        let provider = "providers/weather/provider.toml";
        write(&weather, provider, b"kind = 'wasm'\ncapabilities = []\n");
        write(
            &weather,
            "providers/weather/Cargo.toml",
            b"[dependencies]\nguest = { path = '../../../../guest' }\n",
        );
        let listing = bundled(&shipped).pop().unwrap();
        plugins::install(&own, &[], &listing, &|_| true).unwrap();
        let manifest = own.join("packages/bundled/weather/providers/weather/Cargo.toml");
        let installed = fs::read_to_string(&manifest).unwrap();
        let guest = dir.path().join("guest").canonicalize().unwrap();
        let path = |text: &str| {
            let table: toml::Table = text.parse().unwrap();
            PathBuf::from(table["dependencies"]["guest"]["path"].as_str().unwrap())
        };
        assert_eq!(path(&installed), guest);

        let update = || {
            let done = packages::update(&own, None, &shipped, &|_| Ok(()));
            done.unwrap().pop().unwrap().1
        };
        assert_eq!(update(), Ok(Updated::Bundled), "unchanged");
        write(&weather, "providers/weather/src/lib.rs", b"// new\n");
        assert_eq!(update(), Ok(Updated::Refreshed));
        assert_eq!(path(&fs::read_to_string(&manifest).unwrap()), guest);
    }

    #[test]
    fn words_unfit_to_show_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let plugin = dir.path().join("two-words");
        let long = "x".repeat(WORDS + 1);
        let words = format!(
            "[plugin]\ntitle = \"Safe\\u202Eetis\"\ndescription = \"{long}\"\naccess = \"a\\nb\"\n"
        );
        write(&plugin, "moonframe.toml", words.as_bytes());
        let listing = bundled(&[plugin]).pop().unwrap();
        assert_eq!(listing.title, "Two Words");
        assert_eq!(listing.description, "");
        assert_eq!(listing.access, None);
    }

    /// The files of an app can be newer than the program that runs.
    #[test]
    fn one_for_a_later_moonframe_is_listed_but_never_installed() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let later = dir.path().join("later");
        write(
            &later,
            "mods/later/main.luau",
            b"return mod { view = function() return ui.text 'x' end }",
        );
        let ship = |permission: &str| {
            let manifest = format!("[plugin]\npermissions = ['chats.read', '{permission}']\n");
            write(&later, "moonframe.toml", manifest.as_bytes());
            bundled(std::slice::from_ref(&later)).pop().unwrap()
        };
        let listing = ship("chats.hum");
        assert_eq!(listing.needs().as_deref(), Some("a newer Moonframe"));
        let asked = |asks| panic!("asked {asks:?}");
        let problem = plugins::install(&own, &[], &listing, &asked).unwrap_err();
        assert_eq!(Some(problem), listing.too_new());
        assert!(!own.exists());
        // Agents hear of it, and are told why it can't be turned on.
        let found = plugins::managed(&own, std::slice::from_ref(&later), &[]).unwrap();
        assert_eq!(found[0].problem, listing.too_new());

        // Also one with a field only a later one reads, which an app too old
        // for it would else leave out.
        let manifest = "[plugin]\ntitle = 'Later'\npermissions = ['chats.hum']\nhums = true\n";
        write(&later, "moonframe.toml", manifest.as_bytes());
        let listing = bundled(std::slice::from_ref(&later)).pop().unwrap();
        assert_eq!(listing.title, "Later");
        assert!(listing.too_new().is_some());

        // One listed before its files changed says so without a path.
        let known = ship("chats.poke");
        assert_eq!(known.needs(), None);
        ship("chats.hum");
        let problem = plugins::install(&own, &[], &known, &asked).unwrap_err();
        assert!(
            problem.starts_with("it needs a newer Moonframe"),
            "{problem}"
        );
    }

    #[test]
    fn bundled_install_refuses_unexpected_binaries() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let bad = dir.path().join("bad");
        write(
            &bad,
            "mods/bad/main.luau",
            b"return mod { view = function() return ui.text 'x' end }",
        );
        write(&bad, "mods/bad/helper.bin", b"\x7fELF\0\0");
        let listing = bundled(&[bad]).pop().unwrap();
        let err = plugins::install(&own, &[], &listing, &|_| true).unwrap_err();
        assert!(err.contains("helper.bin"), "{err}");
    }

    #[test]
    fn shipped_plugins_of_simple_and_starter_all_read_cleanly() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let simple = crate::paths::Folders {
            builtin: repo.join("app"),
            host: Some(moonframe_core::AppLayer {
                path: repo.join("apps/simple"),
                keep: Vec::new(),
            }),
            user: None,
            profile: Some("simple".into()),
            bundled: None,
        };
        let simple_plugins = bundled(&simple.bundled_plugins());
        // Every one it names is there. A few by their titles, which a new
        // plugin need not add to.
        assert_eq!(simple_plugins.len(), simple.bundled_plugins().len());
        let names: Vec<&str> = simple_plugins.iter().map(|p| p.title.as_str()).collect();
        for title in [
            "Agent Talk",
            "Beside",
            "Caffeine",
            "Chat List",
            "Checklist",
            "Commonplace",
            "Countdown",
            "Crew",
            "Draw It",
            "Focus Timer",
            "Linear",
            "Memories",
            "Memory Usage",
            "Metrics",
            "Notes",
            "Report Issue",
            "Simple Threads",
            "Stacked",
            "Usage",
            "VMs",
            "Voice",
            "Weather",
        ] {
            assert!(names.contains(&title), "{title}: {names:?}");
        }
        // It measures the app all along, so only once the user turns it on.
        let providers = simple.roots().folders("providers", "provider.toml");
        assert!(providers.contains_key("footprint"));
        assert!(!providers.contains_key("metrics"));

        for plugin in &simple_plugins {
            assert!(!plugin.description.is_empty(), "{}", plugin.title);
            assert_eq!(plugin.needs(), None, "{}", plugin.title);
            // It is released with Simple, so a version of it could only be
            // wrong: too high, it would ship and not install.
            let needs = &plugin.needs;
            assert!(!needs.contains_key("simple"), "{}", plugin.title);
            assert!(
                plugin.miniature.is_some(),
                "{} has no miniature",
                plugin.title
            );
        }

        let starter = crate::paths::Folders {
            builtin: repo.join("app"),
            host: None,
            user: None,
            profile: None,
            bundled: None,
        };
        let starter_plugins = bundled(&starter.bundled_plugins());
        assert_eq!(starter_plugins.len(), starter.bundled_plugins().len());
        assert!(starter_plugins.iter().any(|plugin| plugin.title == "Tasks"));
        for plugin in &starter_plugins {
            assert!(!plugin.description.is_empty(), "{}", plugin.title);
            assert_eq!(plugin.needs(), None, "{}", plugin.title);
            assert!(
                plugin.miniature.is_some(),
                "{} has no miniature",
                plugin.title
            );
        }
    }
}
