//! Plugin repositories from a terminal, for `moonframe mod`.

use {
    super::{
        super::{Approve, Contents, printable},
        Repository, add, added, find, install_approved, refresh, remove,
    },
    std::path::Path,
};

/// Installs `source`: a plugin of a repository that is added, by its name, or
/// a package by its address. A plugin repository there is added instead. The
/// id of what was installed, if anything was.
pub(in super::super) fn install(
    own: &Path,
    source: &str,
    approve: Approve,
) -> Result<Option<String>, String> {
    let cache = crate::paths::cache();
    if let Some(listing) = find(own, &cache, source)?
        && let Some(origin) = &listing.origin
    {
        let id = listing.id();
        let contents = install_approved(own, &id, origin, approve)?;
        return Ok(Some(said(id, &contents)));
    }
    println!("Fetching {source}…");
    let Some(repository) = add(own, &cache, source, None)? else {
        let (id, contents) = super::super::install(own, source, approve)?;
        return Ok(Some(said(id, &contents)));
    };
    print!("Added the plugin repository ");
    show(&repository);
    println!("`moonframe mod install <PLUGIN>` installs one.");
    Ok(None)
}

fn said(id: String, contents: &Contents) -> String {
    println!("Installed {id}: {contents}");
    println!("It is enabled; an open window shows it now.");
    id
}

fn show(repository: &Repository) {
    println!("{} ({})", repository.name, repository.id);
    for plugin in &repository.plugins {
        let name = plugin.id();
        let name = name.rsplit('/').next().unwrap_or_default();
        println!("  {name}: {}", printable(&plugin.description));
    }
}

/// `moonframe mod repositories`, and `words` after it.
pub(in super::super) fn run(own: &Path, words: &[&str]) -> Result<(), String> {
    let cache = crate::paths::cache();
    match words {
        [] => {
            let repositories = added(own, &cache, None)?;
            if repositories.is_empty() {
                println!("No plugin repositories; `moonframe mod install owner/repo` adds one.");
            }
            for repository in repositories {
                match repository.stale {
                    true => match refresh(own, &cache, &repository.id, None) {
                        Ok(repository) => show(&repository),
                        Err(problem) => {
                            show(&repository);
                            eprintln!("  not fetched again: {problem}");
                        },
                    },
                    false => show(&repository),
                }
            }
            Ok(())
        },
        ["remove", id] => remove(own, id).map(|()| {
            println!("Removed the repository {id}; its installed plugins stay.");
        }),
        _ => Err("usage: moonframe mod repositories [remove ID]".to_owned()),
    }
}
