//! What is known of each server beyond its line in the list: whether it is
//! signed in to, how a sign-in under way stands, and what tools it has.

use {
    crate::sign_in::{SignIns, Stage},
    herdr_mcp::gateway::{Auth, Config, Record, Settings, probe},
    std::{
        collections::{BTreeMap, BTreeSet},
        sync::{Arc, Mutex, MutexGuard, PoisonError},
        thread,
    },
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Known {
    /// By name, those that need a sign-in or a key and have it.
    pub(crate) signed_in: BTreeSet<String>,
    pub(crate) stages: BTreeMap<String, Stage>,
    /// How many tools each has, by its key: another address is another server.
    pub(crate) tools: BTreeMap<String, usize>,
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

fn signed_in(config: &Config, settings: &Settings) -> BTreeSet<String> {
    // All at once: each read of the keyring is a call to another process.
    let known = config.all_signed_in().unwrap_or_else(|error| {
        tracing::warn!("mcp: the sign-ins cannot be read: {error}");
        BTreeSet::new()
    });
    settings
        .active()
        .filter(|record| record.server.auth != Auth::None && known.contains(&record.id))
        .map(|record| record.server.name.clone())
        .collect()
}

/// How many tools the servers at an address have, asked of each once. A
/// command is not asked: that would start a program to draw a number.
#[derive(Clone, Default)]
pub(crate) struct Tools {
    counts: Arc<Mutex<BTreeMap<String, usize>>>,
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
        lock(&self.counts).clone()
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
                    for (key, record) in asked {
                        match probe(&config, &record) {
                            Ok(found) => {
                                lock(&tools.counts).insert(key, found.count);
                                told();
                            },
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
    fn unasked(&self, config: &Config) -> Vec<(String, Record)> {
        let Ok(settings) = config.read() else {
            return Vec::new();
        };
        let (known, signed_in) = (self.known(), signed_in(config, &settings));
        settings
            .active()
            .filter(|record| record.server.enabled && record.server.url.is_some())
            .filter(|record| {
                record.server.auth == Auth::None || signed_in.contains(&record.server.name)
            })
            .filter_map(|record| Some((record.key().ok()?, record.clone())))
            .filter(|(key, _)| !known.contains_key(key))
            .collect()
    }
}
