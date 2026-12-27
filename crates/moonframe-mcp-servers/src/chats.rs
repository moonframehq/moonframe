//! Which servers each chat gets. Sheprd's gateway has rules by folder for
//! every server, and each chat of the app works in a folder of its own
//! (`mods/window-3` in the user's), so a rule for that folder is one for that
//! chat. The gateway reads them for each list and call: a chat that runs
//! loses a server at once.

use {
    herdr_mcp::gateway::{Config, Error, Policy, Settings, digest, folder_id},
    moonframe_core::chat_window,
    moonframe_providers::mcp::Picks,
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
    },
};

/// The folder of the chats' windows: the user's mods over the running app.
pub(crate) fn mods() -> Option<PathBuf> {
    let layers = &moonframe_providers::editable()?.layers;
    let (_, user) = layers.iter().rev().find(|(role, _)| role == "user")?;
    Some(user.join("mods"))
}

/// What the gateway knows the folder of `chat` (`window-3`) by, whether or not
/// it is still there.
fn key(mods: &Path, chat: &str) -> Result<String, String> {
    if !chat_window(chat) {
        return Err(format!("`{chat}` is no chat's window"));
    }
    folder_id(&mods.join(chat))
        .or_else(|_| digest(&mods.canonicalize()?.join(chat)))
        .map_err(|error| error.to_string())
}

/// Turns `server` on or off for `chat` alone.
pub(crate) fn switch(
    config: &Config,
    mods: &Path,
    chat: &str,
    server: &str,
    on: bool,
) -> Result<(), String> {
    let key = key(mods, chat)?;
    if !mods.join(chat).is_dir() {
        return Err(format!("the chat of `{chat}` is not on this computer"));
    }
    config
        .edit(|settings| rule(settings, &key, server, on))
        .map_err(told)
}

/// Gives a new `chat` the servers of `picks`, and otherwise what any new one
/// gets: what was switched for the last chat of its name goes. In one write,
/// so its agent never sees half of it.
pub(crate) fn begin(config: &Config, mods: &Path, chat: &str, picks: &Picks) -> Result<(), String> {
    if picks.is_empty() {
        return forget(config, mods, chat);
    }
    let key = key(mods, chat)?;
    config
        .edit(|settings| {
            drop_rules(settings, &key);
            for (server, on) in picks {
                // One removed since it was picked reaches no chat.
                if settings.find(server).is_ok() {
                    rule(settings, &key, server, *on)?;
                }
            }
            Ok(())
        })
        .map_err(told)
}

/// Drops what was switched for `chat`, so another that gets its folder starts
/// as any new one. Writes nothing when nothing was.
pub(crate) fn forget(config: &Config, mods: &Path, chat: &str) -> Result<(), String> {
    let key = key(mods, chat)?;
    let settings = config.read().map_err(told)?;
    let mut policies = settings.policies.values();
    if !policies.any(|policy| policy.folders.contains_key(&key)) {
        return Ok(());
    }
    config
        .edit(|settings| {
            drop_rules(settings, &key);
            Ok(())
        })
        .map_err(told)
}

fn rule(settings: &mut Settings, key: &str, server: &str, on: bool) -> Result<(), Error> {
    let id = settings.find(server)?.id;
    let mut policy = settings.policies.remove(&id).unwrap_or_default();
    if on == policy.future {
        policy.folders.remove(key);
    } else {
        policy.folders.insert(key.to_owned(), on);
    }
    if policy != Policy::default() {
        settings.policies.insert(id, policy);
    }
    Ok(())
}

fn drop_rules(settings: &mut Settings, key: &str) {
    settings.policies.retain(|_, policy| {
        policy.folders.remove(key);
        *policy != Policy::default()
    });
}

fn told(error: Error) -> String {
    match error {
        Error::Limit => "too many chats have servers switched: delete old ones".to_owned(),
        error => error.to_string(),
    }
}

/// The servers a chat does not get, by the name of its window, for each that
/// differs from a new one.
pub(crate) fn without(settings: &Settings, mods: &Path) -> BTreeMap<String, Vec<String>> {
    let ruled: Vec<(&str, &Policy)> = (settings.active())
        .filter_map(|record| {
            let policy = settings.policies.get(&record.id)?;
            let rules = !policy.future || !policy.folders.is_empty();
            rules.then_some((record.server.name.as_str(), policy))
        })
        .collect();
    if ruled.is_empty() {
        return BTreeMap::new();
    }
    let folders = std::fs::read_dir(mods).into_iter().flatten().flatten();
    folders
        .filter_map(|folder| {
            let chat = folder.file_name().into_string().ok()?;
            let key = key(mods, &chat).ok()?;
            let gets = |policy: &Policy| policy.permits(&key);
            if (ruled.iter()).all(|(_, policy)| gets(policy) == policy.future) {
                return None;
            }
            let off = ruled.iter().filter(|(_, policy)| !gets(policy));
            Some((chat, off.map(|(name, _)| (*name).to_owned()).collect()))
        })
        .collect()
}
