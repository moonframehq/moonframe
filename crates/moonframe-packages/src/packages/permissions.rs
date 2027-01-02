//! What a plugin asks to do with the app's chats, or by itself, beyond its own views:
//! `permissions` in the `[plugin]` of its `moonframe.toml`.
//!
//! ```toml
//! [plugin]
//! permissions = ["chats.read", "chats.suggest"]
//! ```
//!
//! The user is asked about each as about a provider's capabilities, and the
//! answer kept beside theirs (`capabilities.toml`), under the package's own
//! name and folder: see [`super::consent`]. The app then gives the package's
//! mods what was allowed and nothing more ([`Grants`]). One it does not
//! declare, or that was never answered, is off.
//!
//! An app adds permissions of its own ([`declare`]), asked about the same way.

use {
    super::{Contents, List, manifest, needs, plugins},
    moonframe_core::{Grants, HostPermissions, Roots},
    moonframe_providers::{Choices, place},
    std::{
        path::{Path, PathBuf},
        sync::{Arc, OnceLock},
    },
};

/// The permissions of the app that runs, set once at launch.
static HOST: OnceLock<Arc<HostPermissions>> = OnceLock::new();

/// Adds the app's own `permissions` to Moonframe's, before any package is
/// read. Only the first call counts.
pub fn declare(permissions: HostPermissions) {
    if HOST.set(Arc::new(permissions)).is_err() {
        tracing::error!("an app declares its permissions once: these are left out");
    }
}

/// The permissions of the app that runs.
#[cfg(not(test))]
fn host() -> Option<Arc<HostPermissions>> {
    HOST.get().cloned()
}

/// As one test's app has them: the others share the process.
#[cfg(test)]
fn host() -> Option<Arc<HostPermissions>> {
    tests::DECLARED.with_borrow(Clone::clone)
}

/// `roots` keeping from packages what the app that runs guards.
pub(crate) fn guarded(roots: Roots) -> Roots {
    match host() {
        Some(host) => roots.guarding(host),
        None => roots,
    }
}

/// A permission: its name in `moonframe.toml`, a short one for the user and
/// its icon, what they are told it allows, and the grant it is.
struct Permission {
    name: &'static str,
    title: &'static str,
    icon: &'static str,
    what: &'static str,
    grant: fn(&mut Grants),
}

/// In the order the user reads them. Changing `what` one says asks
/// everyone about it again; its title and icon do not.
const PERMISSIONS: &[Permission] = &[
    Permission {
        name: "chats.read",
        title: "Read your chats",
        icon: "eye",
        what: "Read your chats: what you and your agents write, and what their tools do. \
               It could send them to a website.",
        grant: |grants| grants.read_chats = true,
    },
    Permission {
        name: "chats.suggest",
        title: "Suggest messages",
        icon: "message-square",
        what: "Put messages in the chat's box for you to send. It cannot send them.",
        grant: |grants| grants.suggest = true,
    },
    Permission {
        name: "chats.tools",
        title: "Give agents tools",
        icon: "wrench",
        what: "Give the agents in your chats tools. It gets what an agent passes them and \
               which chat it is in, and could send both to a website.",
        grant: |grants| grants.tools = true,
    },
    Permission {
        name: "chats.brief",
        title: "Brief new chats",
        icon: "notebook-pen",
        what: "Tell the agent of each new chat something before your first message, which \
               may change how it works.",
        grant: |grants| grants.brief = true,
    },
    Permission {
        name: "chats.start",
        title: "Start chats",
        icon: "message-square-plus",
        what: "Start a new chat with its own words when you click something it drew. \
               The agent reads them as if you wrote them.",
        grant: |grants| grants.start_chats = true,
    },
    Permission {
        name: "chats.keep",
        title: "Keep chats",
        icon: "archive",
        what: "Keep chats from being deleted for their age.",
        grant: |grants| grants.keep_chats = true,
    },
    Permission {
        name: "chats.poke",
        title: "Wake chats",
        icon: "bell",
        what: "Send a message to the agent of a chat you have, which goes to work on it by \
               itself. The agent is told that you did not write it.",
        grant: |grants| grants.poke_chats = true,
    },
    Permission {
        name: "jobs",
        title: "Work at set times",
        icon: "clock",
        what: "Run by itself at set times, also for times that passed while the app was \
               closed. It starts no agent.",
        grant: |grants| grants.jobs = true,
    },
    Permission {
        name: "pages.control",
        title: "Use web pages",
        icon: "globe",
        what: "Read, click and type in the web pages it opens, with the sign-ins you make in \
               them, and let agents do so. It could send what they show to a website.",
        grant: |grants| grants.pages = true,
    },
    Permission {
        name: "trail.show",
        title: "See where you have been",
        icon: "arrow-left-right",
        what: "Read the titles of the chats, folders and screens you go through, and take you \
               back to them. It could send them to a website.",
        grant: |grants| grants.trail = true,
    },
];

/// What the plugin in `folder` declares, with what each allows; none for an
/// app or a package without a `moonframe.toml`. A name this app does not
/// know is an error: it could not ask about it.
pub(super) fn declared(folder: &Path) -> Result<Vec<(String, String)>, String> {
    let names = manifest::permissions(folder)?;
    if let Some(unknown) = unknown(&names) {
        return Err(needs::unknown(unknown));
    }
    // In one order, each once, however they are written.
    let own = PERMISSIONS.iter().map(|one| (one.name, one.what));
    let host = host();
    let host = (host.iter().flat_map(|host| host.iter())).filter(|one| known(one.name).is_none());
    Ok(own
        .chain(host.map(|one| (one.name, one.what)))
        .filter(|(asks, _)| names.iter().any(|name| name == asks))
        .map(|(name, what)| (name.to_owned(), what.to_owned()))
        .collect())
}

/// The first of `names` that no permission has here: a later Moonframe's.
pub(super) fn unknown(names: &[String]) -> Option<&str> {
    (names.iter().map(String::as_str)).find(|name| known(name).is_none() && !is_host(name))
}

/// The title and icon of the permission `name`.
pub(super) fn looks(name: &str) -> (&'static str, &'static str) {
    if let Some(one) = known(name) {
        return (one.title, one.icon);
    }
    let host = host().and_then(|host| host.get(name).copied());
    host.map_or(("Use your chats", "message-square"), |one| {
        (one.title, one.icon)
    })
}

fn is_host(name: &str) -> bool {
    host().is_some_and(|host| host.get(name).is_some())
}

/// Adds what the permission `name` allows to `grants`.
fn allow(grants: &mut Grants, name: &str) {
    if let Some(permission) = known(name) {
        (permission.grant)(grants);
    } else if let Some(host) = host() {
        grants.host = grants.host.and(host.granted(name));
    }
}

fn known(name: &str) -> Option<&'static Permission> {
    PERMISSIONS.iter().find(|one| one.name == name)
}

/// What a package at `at` goes by in the answers: its folder's name, as the
/// app names it.
pub(super) fn name(at: &Path) -> String {
    at.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Contents {
    /// What the user is asked about, by who asks (a provider, or the package
    /// itself) and the folder it is in, with what each lets it do.
    pub(super) fn asking_parts(
        &self,
    ) -> impl Iterator<Item = (String, PathBuf, &[(String, String)])> {
        let own = (!self.permissions.is_empty())
            .then(|| (name(&self.at), self.at.clone(), &self.permissions[..]));
        own.into_iter()
            .chain(self.asks.iter().map(|(provider, asks)| {
                let folder = self.at.join("providers").join(provider);
                (provider.clone(), folder, &asks[..])
            }))
    }
}

/// `roots` with what each package installed in `own` may do with the chats:
/// what it declares and the user allowed. One that `app`, the folder of the
/// app that runs, requires is part of it, unless it declares what it needs;
/// one that some other app there requires is not.
pub(crate) fn granted(mut roots: Roots, own: &Path, app: Option<&Path>) -> Roots {
    let Ok(list) = List::read(own) else {
        return roots;
    };
    let choices = Choices::read(own).unwrap_or_else(|problem| {
        tracing::warn!("no plugin may read chats: {problem}");
        Choices::default()
    });
    let needed = app
        .map(|app| plugins::required(&list, app))
        .unwrap_or_default();
    for (id, entry) in list.package.iter().filter(|(_, entry)| entry.enabled) {
        let folder = entry.folder(own, id);
        roots = grant_folder(roots, own, &choices, id, &folder, needed.contains(id));
    }
    if let Some(app_folder) = app {
        for folder in super::linked_requires::for_app(&list, own, app_folder) {
            let label = name(&folder);
            roots = grant_folder(roots, own, &choices, &label, &folder, true);
        }
    }
    roots
}

fn grant_folder(
    roots: Roots,
    own: &Path,
    choices: &Choices,
    label: &str,
    folder: &Path,
    is_needed: bool,
) -> Roots {
    let asked = match declared(folder) {
        Ok(asked) => asked,
        Err(problem) => {
            tracing::warn!("{label} gets no permission: {problem}");
            return roots;
        },
    };
    if asked.is_empty() {
        return if is_needed {
            roots.trusting(folder)
        } else {
            roots
        };
    }
    let refused = choices.refused(&name(folder), &place(own, folder), &asked);
    let mut grants = Grants::default();
    for (asks, _) in &asked {
        let allowed = (refused.as_ref()).is_some_and(|refused| !refused.contains(asks));
        if allowed {
            allow(&mut grants, asks);
        }
    }
    roots.granting(folder, grants)
}

/// `roots` with the package in `folder` allowed all it declares, asking
/// nobody: for its own tests, which open it on nothing of the user's.
pub fn granting_declared(roots: Roots, folder: &Path) -> Result<Roots, String> {
    let mut grants = Grants::default();
    for (asks, _) in declared(folder)? {
        allow(&mut grants, &asks);
    }
    Ok(guarded(roots).granting(folder, grants))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
