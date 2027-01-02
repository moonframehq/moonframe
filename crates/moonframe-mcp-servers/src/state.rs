//! What is known of each server beyond its line in the list: whether it is
//! signed in to, how a sign-in under way stands, and what tools it has.

use {
    crate::sign_in::{SignIns, Stage},
    herdr_mcp::gateway::{Auth, Config, Error, Record, Settings, probe},
    std::{
        collections::{BTreeMap, BTreeSet},
        sync::{Arc, Mutex, MutexGuard, PoisonError},
        thread,
    },
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Known {
    /// By record key. Keep failures distinct from an empty credential store.
    pub(crate) signed_in: Result<BTreeSet<String>, String>,
    pub(crate) stages: BTreeMap<String, Stage>,
    /// How many tools each has, by its key: another address is another server.
    pub(crate) tools: BTreeMap<String, usize>,
}

impl Default for Known {
    fn default() -> Self {
        Self {
            signed_in: Ok(BTreeSet::new()),
            stages: BTreeMap::new(),
            tools: BTreeMap::new(),
        }
    }
}

impl Known {
    pub(crate) fn read(config: &Config, signs: &SignIns, tools: &Tools) -> Self {
        let settings = config.read().unwrap_or_default();
        Self {
            signed_in: signed_in(config, &settings),
            stages: signs.stages(),
            tools: tools.known(),
        }
    }
}

fn signed_in(config: &Config, settings: &Settings) -> Result<BTreeSet<String>, String> {
    let mut candidates = settings
        .active()
        .filter(|record| record.server.enabled && record.server.auth != Auth::None)
        .peekable();
    if candidates.peek().is_none() {
        return Ok(BTreeSet::new());
    }
    let known = config
        .all_signed_in()
        .map_err(|error| crate::own::told(&error))?;
    candidates
        .filter(|record| known.contains(&record.id))
        .map(|record| record.key().map_err(|error| crate::own::told(&error)))
        .collect()
}

/// A command is only started by an explicit discovery request in Settings.
#[derive(Clone, Default)]
pub(crate) struct Tools {
    inventory: Arc<Mutex<BTreeMap<String, Vec<String>>>>,
    asking: Arc<Mutex<Asking>>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Asking {
    #[default]
    No,
    Yes,
    /// Wanted again meanwhile, for a server the thread did not know of.
    Again,
}

impl Tools {
    fn known(&self) -> BTreeMap<String, usize> {
        lock(&self.inventory)
            .iter()
            .map(|(key, names)| (key.clone(), names.len()))
            .collect()
    }

    pub(super) fn names(&self, binding: &str) -> Option<Vec<String>> {
        lock(&self.inventory)
            .iter()
            .find(|(key, _)| crate::view::opaque(key) == binding)
            .map(|(_, names)| names.clone())
    }

    pub(super) fn discover(&self, config: &Config, record: &Record) -> Result<(), Error> {
        let found = probe(config, record)?;
        if found.tools.len() != found.count {
            return Err(Error::Remote);
        }
        let mut names: Vec<_> = found.tools.into_iter().map(|tool| tool.name).collect();
        names.sort();
        names.dedup();
        lock(&self.inventory).insert(record.key()?, names);
        Ok(())
    }

    /// Asks the servers that are on, signed in to and not asked yet, on a
    /// thread of its own; `told` hears of each answer.
    pub(crate) fn ask(&self, config: &Config, told: impl Fn() + Send + 'static) {
        let mut asked = self.unasked(config);
        if asked.is_empty() {
            return;
        }
        {
            let mut asking = lock(&self.asking);
            if *asking != Asking::No {
                *asking = Asking::Again;
                return;
            }
            *asking = Asking::Yes;
        }
        let (tools, config) = (self.clone(), config.clone());
        let spawned = thread::Builder::new()
            .name("mcp-tools".to_owned())
            .spawn(move || {
                loop {
                    for record in asked {
                        match tools.discover(&config, &record) {
                            Ok(()) => told(),
                            Err(error) => {
                                tracing::info!("mcp: the tools of {}: {error}", record.server.name);
                            },
                        }
                    }
                    if !tools.again() {
                        return;
                    }
                    asked = tools.unasked(&config);
                }
            });
        if spawned.is_err() {
            *lock(&self.asking) = Asking::No;
        }
    }

    /// Whether to look again, or else done.
    fn again(&self) -> bool {
        let mut asking = lock(&self.asking);
        let again = *asking == Asking::Again;
        *asking = if again {
            Asking::Yes
        } else {
            Asking::No
        };
        again
    }

    /// Those to ask, by their key.
    fn unasked(&self, config: &Config) -> Vec<Record> {
        let Ok(settings) = config.read() else {
            return Vec::new();
        };
        let (known, signed_in) = (self.known(), signed_in(config, &settings));
        settings
            .active()
            .filter(|record| record.server.enabled && record.server.url.is_some())
            .filter_map(|record| {
                let key = record.key().ok()?;
                if known.contains_key(&key) {
                    return None;
                }
                let ready = record.server.auth == Auth::None
                    || signed_in.as_ref().is_ok_and(|signed| signed.contains(&key));
                ready.then(|| record.clone())
            })
            .collect()
    }
}
