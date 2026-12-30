//! `moonframe mod <command>`: installing, updating, and sharing packages
//! from a terminal.

use {
    super::{Contents, Updated, repositories},
    std::{
        io::{self, BufRead as _, IsTerminal as _, Write as _},
        path::{Path, PathBuf},
        process::ExitCode,
    },
};

pub(crate) const USAGE: &str = "\
moonframe mod: mods others publish as git repositories

Usage: moonframe mod <COMMAND>

Commands:
  install <SOURCE>[@REF]  clone a package and enable it. SOURCE is
                          github.com/owner/repo, owner/repo (on GitHub), any
                          git URL, or a folder; REF a branch, tag, or commit.
                          A plugin repository, which holds several, each in a
                          folder with a moonframe.toml, is added instead:
                          install its plugins by name
  repositories            the plugin repositories added, and what they list
  repositories remove <ID>
                          forget one; its plugins installed stay
  list                    the installed packages, and what each holds
  update [NAME]           fetch the latest of each package, or of NAME
  remove <NAME>           uninstall a package
  enable <NAME>           lay a disabled package over the app again
  disable <NAME>          keep a package installed, but out of the window
  link <DIR>              use a folder in place as a package, to develop it
  publish <NAME> <OWNER/REPO> [--existing] [--public REVIEW]
                          preview a linked plugin for a new public GitHub
                          repository. --existing checks an empty public repo
                          or a previous publication. Only --public with the
                          review code from the preview publishes anything
  new <DIR>               start a package to publish: a git repository with
                          one mod
  index [DIR] [--check]   write moonframe-plugins.json, which has a large
                          plugin repository load faster, for the plugins in
                          DIR; --check only says if it is current
  icon <DIR>              print the icon the Plugins window shows for the
                          plugin in DIR, for its entry in the reviewed list
  test <DIR>...           run the tests in the tests/ folder of the plugin in
                          each DIR, with no window

NAME is a package's id, as `list` shows it, or its last part.

Options:
  --yes                   install providers, and allow the capabilities
                          they list and the permissions the package
                          declares, without asking

Packages are cloned into packages/ in the user's folder and listed in its
packages.toml. Each is laid between the built-in app and the user's own
folder, so a mod of yours replaces a package's of the same name. A package
is one mod, with main.luau at its root, or laid out like the app folder:
mods/, providers/, components/, style.luau. Prebuilt Wasm providers ship
providers/<name>/provider.wasm beside provider.toml without a Cargo.toml
and run without Rust. Source providers ship Cargo.toml instead and build
after approval on install and update with Cargo and wasm32-wasip2. Each
capability a wasm provider lists (http, moonframe.view, ...) is asked about
once, and so is each permission the package declares in its moonframe.toml
(chats.read, chats.tools, ...); the answers are kept in capabilities.toml, where
false turns one off.
The window picks up every change as it happens.

Share a public plugin with `moonframe mod install github.com/owner/repo`.";

/// Runs `args`, the words after `mod`, on the user's folder `user`, over the
/// app in the `shipped` folders (see [`super::writers_over`]); `None` when
/// that app is not known, so any mod may take the place of one it trusts.
/// `bundled` are the folders of the optional plugins it ships, and `on` of
/// those it ships turned on.
pub fn run(
    user: &Path,
    shipped: Option<&[PathBuf]>,
    bundled: &[PathBuf],
    on: &[PathBuf],
    args: &[String],
) -> ExitCode {
    let yes = args.iter().any(|arg| arg == "--yes" || arg == "-y");
    let words: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|arg| !matches!(*arg, "--yes" | "-y"))
        .collect();
    let writers = super::writers_over(user, shipped.unwrap_or_default());
    let approve_any = |contents: &Contents| {
        if shipped.is_some() {
            return approve(contents, &writers, yes, user);
        }
        let any = all_mods(contents);
        if !any.is_empty() {
            println!(
                "The app of this profile is not here, so which mods and components it trusts is not known; \
                 its own Plugins window knows."
            );
        }
        approve(contents, &any, yes, user)
    };
    // An app runs in a profile of its own; over the user's app it would
    // only add mods its shell has no place for.
    let approve_mod = |contents: &Contents| match &contents.app {
        Some(app) => Err(format!(
            "this is the app {name}, not a mod: `moonframe app install` runs it as a \
             profile of its own",
            name = super::printable(&app.name)
        )),
        None => approve_any(contents),
    };
    let shipped_on = |name: &str| super::plugins::named(user, on, name);
    let done = match words.as_slice() {
        [] | ["help" | "-h" | "--help"] => {
            println!("{USAGE}");
            Ok(())
        },
        ["install", source] => repositories::cli::install(user, source, &approve_mod).map(|id| {
            if let Some(id) = id {
                warn_of_rivals(user, on, &id);
            }
        }),
        ["link", folder] => super::link(user, folder, &approve_mod).map(|(id, contents)| {
            println!("Linked {id}: {contents}");
            println!("Edits to {folder} show in an open window as you save.");
            warn_of_rivals(user, on, &id);
        }),
        ["list"] => list(user, on),
        ["publish", rest @ ..] => super::publish::run(user, rest),
        ["repositories", rest @ ..] => repositories::cli::run(user, rest),
        ["update"] => update(user, None, bundled, &approve_any),
        ["update", name] if shipped_on(name).is_some() => {
            println!("{name} comes with the app, and is updated with it.");
            Ok(())
        },
        ["update", name] => update(user, Some(name), bundled, &approve_any),
        ["remove" | "uninstall", name] if shipped_on(name).is_some() => Err(format!(
            "{name} comes with the app; `moonframe mod disable {name}` turns it off"
        )),
        [turned @ ("enable" | "disable"), name] if shipped_on(name).is_some() => {
            let (ships, on) = (on, *turned == "enable");
            shipped_on(name).map_or(Ok(()), |id| {
                super::plugins::turn(user, &id, on).map(|()| {
                    println!(
                        "{} {id}",
                        if on {
                            "Enabled"
                        } else {
                            "Disabled"
                        }
                    );
                    if on {
                        warn_of_rivals(user, ships, &id);
                    }
                })
            })
        },
        ["remove" | "uninstall", name] => remove_cli(user, name),
        ["enable", name] => super::set_enabled(user, name, true).map(|id| {
            println!("Enabled {id}");
            warn_of_rivals(user, on, &id);
        }),
        ["disable", name] => {
            super::set_enabled(user, name, false).map(|id| println!("Disabled {id}"))
        },
        ["new", folder] => {
            let folder = PathBuf::from(folder);
            super::create(&folder).map(|name| {
                let shown = folder.display();
                println!("Started the package {name} in {shown}: main.luau and a README.");
                println!();
                println!("  moonframe mod link {shown}   see it in the window as you edit");
                println!("  moonframe mod publish {name} <owner>/{name}   preview before sharing");
                println!();
                println!("Then anyone can: moonframe mod install github.com/<you>/{name}");
            })
        },
        _ => Err(format!(
            "unknown command: mod {}\n\n{USAGE}",
            words.join(" ")
        )),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("moonframe mod: {problem}");
            ExitCode::FAILURE
        },
    }
}

/// Says which plugins that are on do the job of `id`, which just turned on:
/// they may all be, but one is usually enough.
fn warn_of_rivals(user: &Path, on: &[PathBuf], id: &str) {
    for rival in super::plugins::rivals(user, on, id).unwrap_or_default() {
        let (job, title) = (&rival.job, super::printable(&rival.title));
        println!("{title} is on too, and is also a {job} plugin: your agents get both.");
        println!(
            "  moonframe mod disable {}   to use only the new one",
            rival.id
        );
    }
}

/// Every mod `contents` brings, in all its parts.
pub fn all_mods(contents: &Contents) -> Vec<String> {
    let parts = contents.parts();
    parts
        .flat_map(|(_, part)| {
            let mods = part.mods.iter().cloned();
            mods.chain(
                part.components()
                    .map(|name| format!("{}{name}", super::DRAWN)),
            )
        })
        .collect()
}

fn remove_cli(user: &Path, name: &str) -> Result<(), String> {
    let list = super::List::read(user)?;
    let id = list.find(name)?;
    if super::plugins::needed(user)?.contains(&id) {
        return Err(format!(
            "{id} is required by the app; `moonframe mod disable {name}` turns it off"
        ));
    }
    super::remove(user, name).map(|id| println!("Removed {id}"))
}

fn list(user: &Path, on: &[PathBuf]) -> Result<(), String> {
    let installed = super::installed(user)?;
    let shipped = super::plugins::installed_with(user, on)?;
    for plugin in shipped.iter().filter(|plugin| plugin.shipped_on) {
        let state = if plugin.enabled {
            ""
        } else {
            ", disabled"
        };
        println!("{} (comes with the app{state})", plugin.id);
    }
    if installed.is_empty() && shipped.iter().any(|plugin| plugin.shipped_on) {
        return Ok(());
    }
    if installed.is_empty() {
        println!("No packages; `moonframe mod install github.com/owner/repo` adds one.");
        return Ok(());
    }
    let versions = repositories::versions(user);
    for package in installed {
        let mut notes = Vec::new();
        if !package.enabled {
            notes.push("disabled".to_owned());
        }
        if package.link {
            notes.push("linked".to_owned());
        }
        if let Some(reference) = package.reference {
            notes.push(format!("@{reference}"));
        }
        let version = versions.get(&package.id).cloned();
        if let Some(commit) = package.commit.or(version) {
            notes.push(commit);
        }
        println!("{} ({})", package.id, notes.join(", "));
        match package.contents {
            Ok(contents) => println!("  {contents}"),
            Err(problem) => println!("  {problem}"),
        }
    }
    Ok(())
}

pub fn update(
    user: &Path,
    name: Option<&str>,
    bundled: &[PathBuf],
    approve: super::Approve,
) -> Result<(), String> {
    let mut failed = 0;
    let id = name
        .map(|name| super::List::read(user)?.find(name))
        .transpose()?;
    let mut done = match &id {
        Some(id) if repositories::holds(id) => Vec::new(),
        _ => super::update(user, name, bundled, approve)?,
    };
    let cache = crate::paths::cache();
    done.extend(repositories::update(user, &cache, id.as_deref(), approve)?);
    for (id, updated) in done {
        match updated {
            Ok(Updated::Current(commit)) => println!("{id}: up to date at {commit}"),
            Ok(Updated::Moved { from, to }) => println!("{id}: {from} → {to}"),
            Ok(Updated::Linked) => println!("{id}: linked, so always current"),
            Ok(Updated::Bundled) => println!("{id}: shipped with the app, up to date"),
            Ok(Updated::Refreshed) => println!("{id}: replaced with the one the app ships now"),
            Err(problem) => {
                failed += 1;
                eprintln!("{id}: {problem}");
            },
        }
    }
    match failed {
        0 => Ok(()),
        1 => Err("a package was not updated".to_owned()),
        _ => Err(format!("{failed} packages were not updated")),
    }
}

/// Asks before a package's providers may run code with the user's access,
/// or its mods may send a built-in provider privileged messages (named in
/// a provider's settings: start agents, commit and push, save files,
/// Keychain, SSH); other mods,
/// components, and styles are Luau the app runs sandboxed. An app's
/// approval covers the packages it ships beside it, which its updates
/// change with it. Then asks which permissions it gets (`chats.read`, ...)
/// and which capabilities its wasm providers may use (`http`, ...), keeping the answers in `user`, the folder it goes in.
pub fn approve(
    contents: &Contents,
    writers: &[String],
    yes: bool,
    user: &Path,
) -> Result<(), String> {
    if contents.asking != super::contents::Asking::Recheck {
        trust(contents, writers, yes)?;
        super::replaced::keep(contents, user, writers)?;
    } else if agree(&super::replaced::unasked(contents, user, writers)?, yes)? {
        super::replaced::keep(contents, user, writers)?;
    }
    super::consent::choose(contents, user, yes, &mut super::consent::ask_in_terminal())
}

/// Whether an installed package may use its own of the app's components and
/// mods `names`, which nobody was asked about: a no leaves the app's in use.
fn agree(names: &[String], yes: bool) -> Result<bool, String> {
    if names.is_empty() || yes {
        return Ok(true);
    }
    println!("This package has its own of what the app draws or trusts, not used so far:");
    for name in names {
        let dir = if name.contains('/') {
            ""
        } else {
            "components/"
        };
        println!("  {dir}{}", super::printable(name));
    }
    println!("In place of the app's, they can do all the app itself can.");
    if !io::stdin().is_terminal() {
        println!("The app's own stay; pass --yes to use the package's.");
        return Ok(false);
    }
    print!("Use them? [y/N] ");
    let _ = io::stdout().flush();
    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|error| error.to_string())?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

fn trust(contents: &Contents, writers: &[String], yes: bool) -> Result<(), String> {
    let (trusted, writing) = contents.privileged(writers);
    let mut binaries = contents.prebuilt_notices().peekable();
    if yes || (trusted.is_empty() && writing.is_empty() && binaries.peek().is_none()) {
        return Ok(());
    }
    for notice in binaries {
        println!("{notice}");
    }
    if !trusted.is_empty() {
        println!("This package has providers that run code as you:");
        for line in &trusted {
            println!("  {line}");
        }
    }
    if !writing.is_empty() {
        println!(
            "This package replaces mods or components that providers trust (to start coding agents, commit and push, save files, read Keychain sign-ins, connect over SSH, grant web hosts, follow feeds, or know where you are):"
        );
        for name in &writing {
            match name.strip_prefix(super::DRAWN) {
                Some(name) => println!(
                    "  components/{name}, which the app draws: it can do all the app itself can"
                ),
                None => println!("  {name}"),
            }
        }
    }
    if !io::stdin().is_terminal() {
        return Err("declined: pass --yes to allow them".to_owned());
    }
    print!("Allow them? [y/N] ");
    let _ = io::stdout().flush();
    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|error| error.to_string())?;
    match answer.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => Ok(()),
        _ => Err("declined".to_owned()),
    }
}
