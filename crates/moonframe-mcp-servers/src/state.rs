//! What is known of each server beyond its line in the list: whether it is
//! signed in to, how a sign-in under way stands, and what tools it has.

use {
    crate::sign_in::{SignIns, Stage},
    herdr_mcp::gateway::{Auth, Config, Settings, probe},
    std::{
        collections::{BTreeMap, BTreeSet},
        sync::{
            Arc, Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
        thread,
    },
};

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
    settings
        .active()
        .filter(|record| record.server.auth != Auth::None)
        .filter(|record| {
            config.signed_in(record).unwrap_or_else(|error| {
                tracing::warn!("mcp: the sign-in of {}: {error}", record.server.name);
                false
            })
        })
        .map(|record| record.server.name.clone())
        .collect()
}

/// How many tools the servers at an address have, asked of each once. A
/// command is not asked: that would start a program to draw a number.
#[derive(Clone, Default)]
pub(crate) struct Tools {
    counts: Arc<Mutex<BTreeMap<String, usize>>>,
    asking: Arc<AtomicBool>,
}

impl Tools {
    fn known(&self) -> BTreeMap<String, usize> {
        self.counts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Asks the servers that are on, signed in to and not asked yet, on a
    /// thread of its own; `told` hears of each answer.
    pub(crate) fn ask(&self, config: &Config, told: impl Fn() + Send + 'static) {
        let Ok(settings) = config.read() else {
            return;
        };
        let (known, signed_in) = (self.known(), signed_in(config, &settings));
        let asked: Vec<_> = settings
            .active()
            .filter(|record| record.server.enabled && record.server.url.is_some())
            .filter(|record| {
                record.server.auth == Auth::None || signed_in.contains(&record.server.name)
            })
            .filter_map(|record| Some((record.key().ok()?, record.clone())))
            .filter(|(key, _)| !known.contains_key(key))
            .collect();
        if asked.is_empty() || self.asking.swap(true, Ordering::AcqRel) {
            return;
        }
        let (tools, config) = (self.clone(), config.clone());
        let spawned = thread::Builder::new()
            .name("mcp-tools".to_owned())
            .spawn(move || {
                for (key, record) in asked {
                    match probe(&config, &record) {
                        Ok(found) => {
                            (tools.counts.lock())
                                .unwrap_or_else(PoisonError::into_inner)
                                .insert(key, found.count);
                            told();
                        },
                        Err(error) => {
                            tracing::info!("mcp: the tools of {}: {error}", record.server.name);
                        },
                    }
                }
                tools.asking.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            self.asking.store(false, Ordering::Release);
        }
    }
}
