//! What was packaged, checked and registered, and its records opened.

use {
    moonframe::{
        Entries,
        player::{Opening, Place, Problem, Started, resources},
    },
    moonframe_player_kit::{
        Package, Seed,
        layout::{ENTRY_ID, MODULE},
        validate,
    },
    moonframe_store::durable::{DurableStore, Error},
    std::{collections::BTreeMap, path::Path},
};

/// Everything before the window, on a worker; `None` when the app runs
/// already.
pub fn open(
    opening: &Opening,
    entries: &Entries,
    store: Option<&Path>,
) -> Result<Option<Started>, Problem> {
    let package = package()?;
    let info = &package.info;
    opening.named(&info.title, &info.version);
    let profile = info.identity.profile();
    let place = match store {
        Some(folder) => Place::within(folder, &profile),
        None => Place::own(&profile)?,
    };
    // Before the records: two processes never have them open.
    if !opening.claim(&place)? {
        return Ok(None);
    }
    register(entries, &package)?;
    let persist = records(&place.store(), package.seed.as_ref())
        .and_then(DurableStore::preload)
        .map_err(|error| unreadable(&error))?;
    Ok(Some(Started {
        profile,
        app_id: info.identity.bundle_id(),
        persist,
    }))
}

/// The app's own files, all there and as they were made.
pub fn package() -> Result<Package, Problem> {
    let resources =
        resources().ok_or_else(|| Problem::new("Nothing was exported beside this program."))?;
    validate(&resources).map_err(|error| {
        let message = match error.location() {
            Some(location) if !error.to_string().contains(location) => {
                format!("{error} ({location})")
            },
            _ => error.to_string(),
        };
        Problem::new(message).with_fix(error.fix())
    })
}

/// Makes the creator's window the entry its shell mounts.
pub fn register(entries: &Entries, package: &Package) -> Result<(), Problem> {
    entries
        .add_received(ENTRY_ID, &package.window)
        .map_err(Problem::new)?;
    entries.set_on_mount([MODULE.to_owned()]);
    Ok(())
}

/// The database at `path`, which starts with `seed` the first time.
pub fn records(path: &Path, seed: Option<&Seed>) -> Result<DurableStore, Error> {
    let mut store = DurableStore::open(path)?;
    let none = BTreeMap::new();
    store.initialize(MODULE, seed.map_or(&none, Seed::parts))?;
    Ok(store)
}

fn unreadable(error: &Error) -> Problem {
    Problem::new(format!("Your records cannot be opened: {error}."))
        .with_fix(Some("They were left as they are."))
}
