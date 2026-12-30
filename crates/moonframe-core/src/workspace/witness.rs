//! What a window is drawn from, told as it changes ([`Witness`]), and drawn
//! again from what was told, with nothing in it able to act
//! ([`Workspace::start_replay`]).
//!
//! Views read their mod's state and `app`, and no clock, so the same of both
//! draws the same window.

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

use {super::*, std::ops::Deref};

/// Hears what the window is drawn from. Called on the main thread, in the
/// middle of an update: it must only hand the values on.
pub trait Witness {
    /// `app.<key>` is `value` now.
    fn host(&self, key: &str, value: Witnessed);
    /// `app.<key>` is gone.
    fn host_gone(&self, key: &str);
    /// The state of a mod, or of an instance, by its key. `Nil` for one that
    /// says `saved = false`: what must not reach a disk is not told either.
    fn state(&self, module: &str, state: &Data);
    /// The window itself changed.
    fn look(&self, look: &WitnessedLook);
}

/// A value of the host's, shared with the window rather than copied.
#[derive(Clone, Debug)]
pub struct Witnessed(SharedData);

impl Deref for Witnessed {
    type Target = Data;

    fn deref(&self) -> &Data {
        &self.0
    }
}

/// What of the window itself views can read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WitnessedLook {
    pub window: WindowState,
    pub dark: bool,
    pub system_dark: Option<bool>,
    pub zoom: f32,
}

/// Who hears, and what they were last told of the window itself.
pub(super) struct Watching {
    pub(super) witness: Box<dyn Witness>,
    look: Option<WitnessedLook>,
}

/// The states a replay draws, and into which load of a module each was put.
#[derive(Default)]
pub(super) struct Replayed {
    states: BTreeMap<String, Data>,
    put: BTreeMap<String, (u64, u64)>,
}

/// Rounds of drawing, each of which can mount what the next puts a state in.
const ROUNDS: usize = 8;

impl Workspace {
    /// Tells `witness` everything the window is drawn from, now and as it
    /// changes. Previews and scratch windows are left out.
    pub fn witness(&mut self, witness: Box<dyn Witness>) {
        for (key, value) in &self.host {
            witness.host(key, Witnessed(value.clone()));
        }
        let slots = self
            .listeners()
            .filter(|(key, _)| !scratch(key) && !key.starts_with(DEMO));
        for (key, slot) in slots {
            match slot.module.as_ref() {
                Some(module) if !module.is_saved() => witness.state(key, &Data::Nil),
                Some(module) => {
                    if let Ok(state) = module.state() {
                        witness.state(key, &state);
                    }
                },
                None => {},
            }
        }
        self.witness = Some(Watching {
            witness,
            look: None,
        });
        self.witness_look();
    }

    /// Whether what `module` holds may be kept: neither it nor anything it is
    /// drawn in says `saved = false`, and none is a preview or a scratch mod.
    pub fn is_kept(&self, module: &str) -> bool {
        let mut at = module;
        loop {
            let saved = self
                .slot(at)
                .and_then(|slot| slot.module.as_ref())
                .is_some_and(Module::is_saved);
            if !saved || scratch(at) || at.starts_with(DEMO) {
                return false;
            }
            let Some(mounted) = self.instances.get(at) else {
                return true;
            };
            at = &mounted.owner;
        }
    }

    /// Tells nobody from here on.
    pub fn end_witness(&mut self) {
        self.witness = None;
    }

    /// Whether `module` is the shell, or a component of the shell's own: none in
    /// a mod it mounts, which may be anybody's.
    pub fn is_shells(&self, module: &str) -> bool {
        let mut at = module;
        while let Some(mounted) = self.instances.get(at) {
            if matches!(mounted.of, InstanceOf::Mod(_)) {
                return false;
            }
            at = &mounted.owner;
        }
        at == SHELL
    }

    pub(super) fn witness_host(&self, key: &str) {
        let Some(watching) = &self.witness else {
            return;
        };
        match self.host.get(key) {
            Some(value) => watching.witness.host(key, Witnessed(value.clone())),
            None => watching.witness.host_gone(key),
        }
    }

    pub(super) fn witness_look(&mut self) {
        let Some(watching) = &mut self.witness else {
            return;
        };
        let look = WitnessedLook {
            window: self.window,
            dark: self.dark,
            system_dark: self.system_dark,
            zoom: self.zoom,
        };
        if watching.look != Some(look) {
            watching.look = Some(look);
            watching.witness.look(&look);
        }
    }

    /// Makes this a window that only shows: from now on no message is
    /// delivered or sent, no command runs and no provider is wanted, and
    /// its modules have the states [`Self::replay_state`] gives them.
    pub fn start_replay(&mut self) {
        self.replayed = Some(Replayed::default());
        self.outbox.clear();
        self.requests.clear();
    }

    pub fn is_replay(&self) -> bool {
        self.replayed.is_some()
    }

    /// `app.<key>` from the next [`Self::replay_settle`] on.
    pub fn replay_host(&mut self, key: &str, value: Option<Data>) {
        match value {
            Some(value) => self.host.insert(key.to_owned(), SharedData::new(value)),
            None => self.host.remove(key),
        };
    }

    /// The state of `module` from the next [`Self::replay_settle`] on, or
    /// from when it is mounted. `Nil` leaves it as it starts.
    pub fn replay_state(&mut self, module: &str, state: Data) {
        let Some(replayed) = &mut self.replayed else {
            return;
        };
        replayed.put.remove(module);
        replayed.states.insert(module.to_owned(), state);
    }

    /// Draws what [`Self::replay_host`] and [`Self::replay_state`] changed.
    pub fn replay_settle(&mut self) {
        for _ in 0..ROUNDS {
            self.put_replayed();
            self.render();
            // What `init` sent goes nowhere.
            drop(self.take_pending());
            if !self.put_replayed() {
                break;
            }
        }
    }

    /// Puts the states in the modules loaded since. Whether there were any.
    fn put_replayed(&mut self) -> bool {
        let Some(mut replayed) = self.replayed.take() else {
            return false;
        };
        let keys: Vec<String> = self.listeners().map(|(key, _)| key.to_owned()).collect();
        let mut any = false;
        for key in keys {
            let Some(slot) = self.slot_mut(&key) else {
                continue;
            };
            slot.fresh = false;
            let load = (slot.action_lifetime(&key), slot.loads);
            if replayed.put.get(&key) == Some(&load) {
                continue;
            }
            let Some(state) = replayed
                .states
                .get(&key)
                .filter(|state| **state != Data::Nil)
            else {
                continue;
            };
            let Some(module) = &mut slot.module else {
                continue;
            };
            if let Err(error) = module.put_state(state) {
                slot.update_error = Some(error);
            }
            slot.dirty = Some(ViewCause::Update);
            replayed.put.insert(key, load);
            any = true;
        }
        self.replayed = Some(replayed);
        any
    }
}
