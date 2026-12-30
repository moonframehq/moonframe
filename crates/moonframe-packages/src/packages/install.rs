//! Installing, linking, updating, enabling, and removing packages.

use {
    super::{
        App, Contents, DIR, Entry, List,
        git::{checkout, git, head, resolve, short},
        plugins::refresh,
        repositories,
        source::{Source, expand_home, package_name},
    },
    std::{
        fs,
        io::ErrorKind,
        path::{Path, PathBuf},
    },
};

/// Asked before a package's code may run: `Err` refuses it.
pub(crate) type Approve<'a> = &'a dyn Fn(&Contents) -> Result<(), String>;

/// Clones `source` into the user's folder and enables it.
pub fn install(user: &Path, source: &str, approve: Approve) -> Result<(String, Contents), String> {
    let source = Source::parse(source)?;
    let entry = Entry {
        url: source.url,
        reference: source.reference,
        link: false,
        bundled: false,
        enabled: true,
    };
    let clone = |packages: &Path, incoming: &Path| {
        git(packages, &[
            "clone",
            "--quiet",
            "--",
            &entry.url,
            &incoming.display().to_string(),
        ])?;
        match &entry.reference {
            Some(reference) => checkout(incoming, Some(reference)),
            None => Ok(()),
        }
    };
    let contents = put(user, &source.id, &entry, &clone, approve)?;
    Ok((source.id, contents))
}

/// Has `fetch` make the package `id` in a folder beside the others, given
/// theirs and its own, then moves it into place, lists it as `entry` and so
/// enables it, once `approve` allows it.
pub(super) fn put(
    user: &Path,
    id: &str,
    entry: &Entry,
    fetch: &dyn Fn(&Path, &Path) -> Result<(), String>,
    approve: Approve,
) -> Result<Contents, String> {
    let name = package_name(id);
    let mut list = List::read(user)?;
    if list.package.contains_key(id) {
        return Err(format!(
            "{id} is already installed; `moonframe mod update {name}` fetches the latest"
        ));
    }
    let packages = user.join(DIR);
    let target = packages.join(id);
    if target.exists() {
        return Err(format!(
            "{} already exists; move it away first",
            target.display()
        ));
    }
    // Made beside the others, so it moves into place in one rename.
    let incoming = packages.join(format!(".incoming-{}", std::process::id()));
    let _ = fs::remove_dir_all(&incoming);
    fs::create_dir_all(&packages).map_err(|error| format!("{}: {error}", packages.display()))?;
    let installed = (|| {
        fetch(&packages, &incoming)?;
        let mut contents = Contents::read(&incoming, name)?;
        contents.asking = super::contents::Asking::Fresh;
        contents.placed(&target);
        let pending = contents.prepare(approve)?;
        contents.build_providers(&incoming)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        pending.apply(|| {
            fs::rename(&incoming, &target)
                .map_err(|error| format!("{}: {error}", target.display()))?;
            list.package.insert(id.to_owned(), entry.clone());
            list.write(user).inspect_err(|_| {
                // Unlisted, the folder would only block the next install.
                let _ = fs::remove_dir_all(&target);
            })
        })?;
        Ok(contents)
    })();
    let contents = match installed {
        Ok(contents) => contents,
        Err(problem) => {
            let _ = fs::remove_dir_all(&incoming);
            return Err(problem);
        },
    };
    Ok(contents)
}

/// Uses `folder` in place as a package, so edits show as they are made.
pub fn link(user: &Path, folder: &str, approve: Approve) -> Result<(String, Contents), String> {
    link_as(user, folder, approve, super::contents::Asking::Fresh)
}

/// Links a package an app ships beside it, which was approved with the
/// app: its providers' capabilities are asked about only where the app's
/// approval, in this same command, did not answer them.
pub fn link_shipped(
    user: &Path,
    folder: &str,
    approve: Approve,
) -> Result<(String, Contents), String> {
    link_as(user, folder, approve, super::contents::Asking::Shipped)
}

fn link_as(
    user: &Path,
    folder: &str,
    approve: Approve,
    asking: super::contents::Asking,
) -> Result<(String, Contents), String> {
    let folder = expand_home(folder);
    let folder = folder
        .canonicalize()
        .map_err(|error| format!("{}: {error}", folder.display()))?;
    let name = folder
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} has no name", folder.display()))?;
    let url = folder.display().to_string();
    let mut list = List::read(user)?;
    if let Some(id) = list.linked(&folder) {
        return Err(format!("{id} is already installed"));
    }
    // Two folders of one name, such as `a/shared` and `b/shared`, are two
    // packages.
    let mut id = format!("local/{name}");
    let mut n = 1;
    while list.package.contains_key(&id) {
        n += 1;
        id = format!("local/{name}-{n}");
    }
    let mut contents = Contents::read(&folder, name)?;
    contents.asking = asking;
    contents.placed(&folder);
    approve(&contents)?;
    list.package.insert(id.clone(), Entry {
        url,
        reference: None,
        link: true,
        bundled: false,
        enabled: true,
    });
    list.write(user)?;
    Ok((id, contents))
}

/// What `update` did to one package.
#[derive(Debug, PartialEq)]
pub(crate) enum Updated {
    Current(String),
    Moved {
        from: String,
        to: String,
    },
    Linked,
    /// Shipped with the app, and the same as what it ships now.
    Bundled,
    /// Shipped with the app, and replaced with what it ships now.
    Refreshed,
}

/// Fetches each named package, or all of them, and checks out the latest
/// of what it follows; a plugin shipped with the app is copied again from
/// its folder in `bundled` where that has changed. A package whose new
/// version `approve` refuses stays where it was. Those of plugin repositories
/// are [`repositories::update`]'s.
pub(crate) fn update(
    user: &Path,
    query: Option<&str>,
    bundled: &[PathBuf],
    approve: Approve,
) -> Result<Vec<(String, Result<Updated, String>)>, String> {
    let list = List::read(user)?;
    let ids = match query {
        Some(query) => {
            let id = list.find(query)?;
            if list.package[&id].only_off(user, &id) {
                return Err(format!("{id} comes with the app, and is updated with it"));
            }
            vec![id]
        },
        None => (list.package.iter())
            .filter(|(id, entry)| !entry.only_off(user, id) && !repositories::holds(id))
            .map(|(id, _)| id.clone())
            .collect(),
    };
    Ok(ids
        .into_iter()
        .map(|id| {
            let entry = &list.package[&id];
            let folder = entry.folder(user, &id);
            let name = package_name(&id);
            let updated = if entry.link {
                // Used in place, so edits reach it without an update: its
                // providers' capabilities are checked again, never its code.
                recheck(&folder, name, false, approve).map(|()| Updated::Linked)
            } else if entry.bundled {
                // Copied from the app; not a git repository.
                match refresh(&folder, name, bundled, approve) {
                    Ok(true) => Ok(Updated::Refreshed),
                    Ok(false) => recheck(&folder, name, true, approve).map(|()| Updated::Bundled),
                    Err(problem) => Err(problem),
                }
            } else {
                let links = list.links_inside(&folder);
                match update_one(&folder, name, entry.reference.as_deref(), &links, approve) {
                    // Nothing new to fetch; what it may do is still asked
                    // about where unanswered (installed before answers were
                    // kept) or changed.
                    Ok(Updated::Current(at)) => {
                        recheck(&folder, name, false, approve).map(|()| Updated::Current(at))
                    },
                    other => other,
                }
            };
            if matches!(updated, Ok(Updated::Moved { .. } | Updated::Refreshed)) {
                super::plugins::noted(user, &id, false);
            }
            (id, updated)
        })
        .collect())
}

/// Asks about the capabilities of the package at `folder` that are not
/// answered about the reach they have now; never about its code.
pub(super) fn recheck(
    folder: &Path,
    name: &str,
    bundled: bool,
    approve: Approve,
) -> Result<(), String> {
    let mut contents = if bundled {
        Contents::read_bundled(folder, name)?
    } else {
        Contents::read(folder, name)?
    };
    contents.asking = super::contents::Asking::Recheck;
    contents.placed(folder);
    approve(&contents)
}

fn update_one(
    folder: &Path,
    name: &str,
    reference: Option<&str>,
    links: &[PathBuf],
    approve: Approve,
) -> Result<Updated, String> {
    if !folder.is_dir() {
        return Err(format!(
            "{} is missing; remove the package and install it again",
            folder.display()
        ));
    }
    let before = head(folder)?;
    git(folder, &["fetch", "--quiet", "--tags", "--force", "origin"])?;
    // The default branch may have changed; following it is best effort.
    let _ = git(folder, &["remote", "set-head", "origin", "--auto"]);
    let after = resolve(folder, reference)?;
    if after == before {
        return Ok(Updated::Current(short(&after)));
    }
    // The package's folder is a live layer: an open window would start a
    // new provider the moment it appeared there. So the new version is
    // read in a checkout of its own, outside every layer, and reaches the
    // folder only once approved.
    let incoming = folder.with_file_name(format!(".incoming-{}", std::process::id()));
    let _ = fs::remove_dir_all(&incoming);
    let shown = incoming.display().to_string();
    git(folder, &[
        "worktree", "add", "--quiet", "--detach", &shown, &after,
    ])?;
    let approved = Contents::read(&incoming, name)
        .and_then(|mut contents| {
            contents.add_links(&incoming, links)?;
            contents.placed(folder);
            // An app is asked about once, as a whole, and brings what it
            // requires: a plugin must not turn into one behind an update.
            match (App::read(folder)?.is_some(), contents.app.is_some()) {
                (false, true) => Err(format!("{name} is now an app; install it as one")),
                (true, false) => Err(format!("{name} is no longer an app; remove it first")),
                _ => Ok(contents),
            }
        })
        .and_then(|mut contents| {
            let pending = contents.prepare(approve)?;
            contents.build_providers(&incoming)?;
            Ok(pending)
        });
    let _ = git(folder, &["worktree", "remove", "--force", &shown]);
    let _ = fs::remove_dir_all(&incoming);
    let _ = git(folder, &["worktree", "prune"]);
    approved?.apply(|| {
        git(folder, &["checkout", "--quiet", "--detach", &after])
            .map_err(|problem| format!("cannot check out {}: {problem}", short(&after)))
    })?;
    Ok(Updated::Moved {
        from: short(&before),
        to: short(&after),
    })
}

/// Uninstalls a package; a linked folder is left as it is.
pub(crate) fn remove(user: &Path, query: &str) -> Result<String, String> {
    let mut list = List::read(user)?;
    let id = list.find(query)?;
    let Some(entry) = list.package.remove(&id) else {
        return Err(format!("no package `{id}`"));
    };
    // Another put there later must not be trusted for what this one was, so
    // it stays while that can't be forgotten.
    super::unasked::set(user, &id, false)?;
    super::plugins::forget(user, &id)?;
    // The folder goes first: listed but missing, `update` names it; unlisted
    // but there, it would block the next install.
    if !entry.link {
        let folder = entry.folder(user, &id);
        match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(format!("{}: {error}", folder.display()));
            },
            _ => {},
        }
        // Drops the owner and host folders it leaves empty.
        let packages = user.join(DIR);
        for parent in folder.ancestors().skip(1) {
            if parent == packages
                || !parent.starts_with(&packages)
                || fs::remove_dir(parent).is_err()
            {
                break;
            }
        }
    }
    list.write(user)?;
    Ok(id)
}

/// Turns a package on or off without uninstalling it.
pub(crate) fn set_enabled(user: &Path, query: &str, enabled: bool) -> Result<String, String> {
    let mut list = List::read(user)?;
    let id = list.find(query)?;
    if let Some(entry) = list.package.get_mut(&id) {
        entry.enabled = enabled;
    }
    list.write(user)?;
    Ok(id)
}

/// One installed package, for `mod list`.
pub struct Installed {
    pub id: String,
    pub(crate) enabled: bool,
    pub link: bool,
    pub reference: Option<String>,
    /// The checked-out commit, abbreviated.
    pub commit: Option<String>,
    pub contents: Result<Contents, String>,
    pub folder: PathBuf,
}

pub fn installed(user: &Path) -> Result<Vec<Installed>, String> {
    Ok(List::read(user)?
        .package
        .into_iter()
        .filter(|(id, entry)| !entry.only_off(user, id))
        .map(|(id, entry)| {
            let folder = entry.folder(user, &id);
            let name = package_name(&id).to_owned();
            Installed {
                commit: head(&folder).ok().map(|commit| short(&commit)),
                contents: if folder.is_dir() {
                    if entry.bundled {
                        Contents::read_bundled(&folder, &name)
                    } else {
                        Contents::read(&folder, &name)
                    }
                } else {
                    Err(format!("{} is missing", folder.display()))
                },
                id,
                enabled: entry.enabled,
                link: entry.link,
                reference: entry.reference,
                folder,
            }
        })
        .collect())
}
