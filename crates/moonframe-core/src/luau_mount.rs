//! Luau components a mod draws from source text, `ui.luau { source = ... }`:
//! a mod's main chunk, `mod { init, update, view }`, run in the mods'
//! sandbox on a worker thread and drawn with the mods' elements.
//!
//! The source may come from anywhere (a note, an agent, an import), so it is
//! untrusted: it sees no `app` data, its controls reach only its own
//! `update`, it runs no app commands, and it runs under tighter instruction,
//! memory and element budgets than an installed mod. Its one way out is a
//! send to `parent`, which reaches the mod that drew it as that mod's `send`
//! message with `data` added. Only checked data leaves its thread: the trees
//! it draws, its errors, and what it sends. Its mod answers it with a send
//! to `luau:<id>`, which reaches its `update`.
//!
//! Until the mod vouches for it (`trusted`) or lists its hash in `approved`,
//! it shows as code with a Run button; Run approves its hash for the mod
//! this session and tells the mod (`run`, with `hash` added) so it can keep
//! the approval.

// keep-sorted start
mod check;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
mod worker;
// keep-sorted end

use {
    crate::{Data, LuauMount, Node, Stylesheet},
    std::{
        cell::RefCell,
        collections::{BTreeMap, BTreeSet},
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
            mpsc::{self, Receiver, Sender},
        },
    },
    worker::{Job, Outcome},
};

/// Bytes of a component's source; a longer one is refused where it is drawn.
pub const MAX_SOURCE: usize = 32 * 1024;
/// Luau's interrupt checks per call (a mod gets 10,000,000).
pub(crate) const INTERRUPTS: u64 = 200_000;
/// The memory one component's state may use (a mod gets 64 MiB).
pub(crate) const MEMORY: usize = 2 * 1024 * 1024;
/// Elements one view may draw.
pub(crate) const MAX_NODES: usize = 400;
/// Bytes of text one view may hold, counting a string each time it is
/// named, keys included.
pub(crate) const MAX_VIEW_TEXT: usize = 512 * 1024;
/// Values (table keys and values, counted each time) one view may hold.
pub(crate) const MAX_VIEW_VALUES: usize = 50_000;
/// Bytes of what one send to `parent` may carry, as [`Data`] counts them.
pub(crate) const MAX_DATA: usize = 8 * 1024;
/// Components one workspace keeps; showing another forgets the one used
/// longest ago.
const MAX_SLOTS: usize = 64;

/// How the module that drew a component names it in a send's `to`:
/// `luau:<id>`.
pub(crate) const LOCAL: &str = "luau:";

/// Where a component's controls send from: `<mod>/luau:<id>`.
pub(crate) fn key(owner: &str, id: &str) -> String {
    format!("{owner}/luau:{id}")
}

/// Whether `name` is where a `ui.luau` component's controls send from.
/// Mod names and instance keys never hold `/luau:`.
pub fn is_key(name: &str) -> bool {
    name.contains("/luau:")
}

/// Calls the app back when the worker has something for it.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// What a `ui.luau` shows this frame.
#[derive(Debug, PartialEq)]
pub enum Shown<'a> {
    /// Its source, with a Run button: neither trusted nor approved.
    Code,
    /// Loading, before its first view.
    Starting,
    /// Its last view, drawn as if by the module `key`, whose controls send
    /// to the component.
    Drawn { key: &'a str, tree: &'a Node },
    /// Its source, `update` or `view` failed, or what it drew is refused.
    Failed { key: &'a str, error: &'a str },
    /// Unloaded to make room for others; it runs again from the start when
    /// asked.
    Paused { key: &'a str },
}

enum State {
    Starting,
    Drawn(Box<Node>),
    Failed(String),
    Paused,
}

struct Slot {
    key: String,
    hash: String,
    source: Arc<str>,
    state: State,
    /// Its latest load; outcomes of earlier ones are stale.
    run: u64,
    /// What a send to `parent` reaches the mod as.
    send: Option<Data>,
    /// When it was last shown, to forget the one used longest ago.
    used: u64,
}

/// What drawing asked for, done after the frame.
enum Request {
    Load {
        owner: String,
        mount: Box<LuauMount>,
    },
    Send {
        owner: String,
        id: String,
        send: Option<Data>,
    },
}

/// One workspace's components: what each last drew, kept by its mod and
/// `id`, and the hashes approved this session.
pub(crate) struct Mounts {
    group: u64,
    slots: BTreeMap<String, BTreeMap<String, Slot>>,
    /// `(mod, hash)` pairs the person ran this session.
    approved: BTreeSet<(String, String)>,
    requests: RefCell<Vec<Request>>,
    /// Shown this frame, by key, for [`Slot::used`].
    shown: RefCell<BTreeSet<String>>,
    runs: u64,
    ticks: u64,
    reply: Sender<Outcome>,
    outcomes: Receiver<Outcome>,
    waker: Option<Waker>,
}

impl Default for Mounts {
    fn default() -> Self {
        static GROUPS: AtomicU64 = AtomicU64::new(0);
        let (reply, outcomes) = mpsc::channel();
        Self {
            group: GROUPS.fetch_add(1, Ordering::Relaxed),
            slots: BTreeMap::new(),
            approved: BTreeSet::new(),
            requests: RefCell::default(),
            shown: RefCell::default(),
            runs: 0,
            ticks: 0,
            reply,
            outcomes,
            waker: None,
        }
    }
}

impl Drop for Mounts {
    fn drop(&mut self) {
        let _ = worker::jobs().send(Job::Forget { group: self.group });
    }
}

/// What a send to `parent` delivers: the mod's `send` message with `data`.
pub(crate) struct Delivery {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) msg: Data,
}

impl Mounts {
    pub(crate) fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    /// What `mount`, drawn by `owner`, shows now; asks for a load after the
    /// frame when it is new, or its source changed.
    pub(crate) fn show(&self, owner: &str, mount: &LuauMount) -> Shown<'_> {
        let slot = self
            .slots
            .get(owner)
            .and_then(|slots| slots.get(&mount.id))
            .filter(|slot| slot.hash == mount.hash);
        let runs = mount.runs
            || slot.is_some()
            || self
                .approved
                .contains(&(owner.to_owned(), mount.hash.clone()));
        if !runs {
            return Shown::Code;
        }
        let Some(slot) = slot else {
            self.requests.borrow_mut().push(Request::Load {
                owner: owner.to_owned(),
                mount: Box::new(mount.clone()),
            });
            return Shown::Starting;
        };
        if slot.send != mount.send {
            self.requests.borrow_mut().push(Request::Send {
                owner: owner.to_owned(),
                id: mount.id.clone(),
                send: mount.send.clone(),
            });
        }
        self.shown.borrow_mut().insert(slot.key.clone());
        let key = slot.key.as_str();
        match &slot.state {
            State::Starting => Shown::Starting,
            State::Drawn(tree) => Shown::Drawn { key, tree },
            State::Failed(error) => Shown::Failed { key, error },
            State::Paused => Shown::Paused { key },
        }
    }

    /// Notes which components the last frame showed, and starts the loads
    /// it asked for, with `sheet` to read what they draw against; true when
    /// it asked for any. Every frame, so [`Slot::used`] is the last frame
    /// that showed each.
    pub(crate) fn after_frame(&mut self, sheet: &Stylesheet) -> bool {
        self.ticks += 1;
        let shown = std::mem::take(self.shown.get_mut());
        if !shown.is_empty() {
            for slot in self.slots.values_mut().flat_map(BTreeMap::values_mut) {
                if shown.contains(&slot.key) {
                    slot.used = self.ticks;
                }
            }
        }
        let requests = std::mem::take(self.requests.get_mut());
        let asked = !requests.is_empty();
        for request in requests {
            match request {
                Request::Load { owner, mount } => self.load(owner, *mount, sheet),
                Request::Send { owner, id, send } => {
                    if let Some(slot) = self.slot_mut(&owner, &id) {
                        slot.send = send;
                    }
                },
            }
        }
        asked
    }

    fn slot_mut(&mut self, owner: &str, id: &str) -> Option<&mut Slot> {
        self.slots.get_mut(owner)?.get_mut(id)
    }

    fn load(&mut self, owner: String, mount: LuauMount, sheet: &Stylesheet) {
        // Asked twice in one frame (a mod in two places).
        if self
            .slots
            .get(&owner)
            .and_then(|slots| slots.get(&mount.id))
            .is_some_and(|slot| slot.hash == mount.hash)
        {
            return;
        }
        let count: usize = self.slots.values().map(BTreeMap::len).sum();
        let replaces = self.slot_mut(&owner, &mount.id).is_some();
        if count >= MAX_SLOTS && !replaces {
            self.forget_oldest();
        }
        self.runs += 1;
        let key = key(&owner, &mount.id);
        self.start(&key, self.runs, &mount.source, sheet);
        let slot = Slot {
            key,
            hash: mount.hash,
            source: mount.source,
            state: State::Starting,
            run: self.runs,
            send: mount.send,
            used: self.ticks,
        };
        self.slots.entry(owner).or_default().insert(mount.id, slot);
    }

    fn start(&self, key: &str, run: u64, source: &Arc<str>, sheet: &Stylesheet) {
        let _ = worker::jobs().send(Job::Load {
            group: self.group,
            key: key.to_owned(),
            run,
            source: source.clone(),
            sheet: Box::new(sheet.clone()),
            reply: self.reply.clone(),
            waker: self.waker.clone(),
        });
    }

    fn forget_oldest(&mut self) {
        let oldest = self
            .slots
            .iter()
            .flat_map(|(owner, slots)| slots.iter().map(move |(id, slot)| (slot.used, owner, id)))
            .min()
            .map(|(_, owner, id)| (owner.clone(), id.clone()));
        if let Some((owner, id)) = oldest
            && let Some(slots) = self.slots.get_mut(&owner)
            && let Some(slot) = slots.remove(&id)
        {
            if slots.is_empty() {
                self.slots.remove(&owner);
            }
            let _ = worker::jobs().send(Job::Drop {
                group: self.group,
                key: slot.key,
            });
        }
    }

    /// The person pressed Run on `owner`'s component with `hash`: it runs
    /// from the next frame on, wherever `owner` draws it.
    pub(crate) fn approve(&mut self, owner: &str, hash: &str) {
        self.approved.insert((owner.to_owned(), hash.to_owned()));
    }

    /// Runs the component at `key` again from the start, after it failed or
    /// was paused.
    pub(crate) fn restart(&mut self, key: &str, sheet: &Stylesheet) {
        self.runs += 1;
        let run = self.runs;
        let Some(slot) = self
            .slots
            .values_mut()
            .flat_map(BTreeMap::values_mut)
            .find(|slot| slot.key == key)
        else {
            return;
        };
        slot.state = State::Starting;
        slot.run = run;
        let source = slot.source.clone();
        self.start(key, run, &source, sheet);
    }

    /// Hands a message to the component at `key`: from one of its controls
    /// the person used (`by_person`), or from its mod.
    pub(crate) fn message(&self, key: &str, msg: Data, by_person: bool) {
        let _ = worker::jobs().send(Job::Message {
            group: self.group,
            key: key.to_owned(),
            msg,
            by_person,
        });
    }

    /// The mod that drew the component at `key`.
    pub(crate) fn owner_of(&self, key: &str) -> Option<&str> {
        self.slots
            .iter()
            .find(|(_, slots)| slots.values().any(|slot| slot.key == key))
            .map(|(owner, _)| owner.as_str())
    }

    /// Applies what the components did since the last poll: whether one
    /// drew anew, and what they sent their mods.
    pub(crate) fn poll(&mut self) -> (bool, Vec<Delivery>) {
        let mut drawn = false;
        let mut sent = Vec::new();
        let outcomes: Vec<Outcome> = self.outcomes.try_iter().collect();
        for outcome in outcomes {
            let (key, run) = outcome.run();
            let Some((owner, slot)) = self.slots.iter_mut().find_map(|(owner, slots)| {
                slots
                    .values_mut()
                    .find(|slot| slot.key == key)
                    .map(|slot| (owner, slot))
            }) else {
                continue;
            };
            if slot.run != run {
                continue;
            }
            match outcome {
                Outcome::Drawn { tree, .. } => {
                    slot.state = match tree {
                        Ok(tree) => State::Drawn(tree),
                        Err(error) => State::Failed(error),
                    };
                    drawn = true;
                },
                Outcome::Paused { .. } => {
                    slot.state = State::Paused;
                    drawn = true;
                },
                Outcome::Sent {
                    data, by_person, ..
                } => {
                    if let Some(send) = &slot.send {
                        // `person`: a control the person used caused it, so
                        // the mod may act on it as the person's.
                        let mut fields = BTreeMap::from([("data".to_owned(), data)]);
                        if by_person {
                            fields.insert("person".to_owned(), Data::Bool(true));
                        }
                        sent.push(Delivery {
                            from: slot.key.clone(),
                            to: owner.clone(),
                            msg: crate::with_fields(send, fields),
                        });
                    }
                },
            }
        }
        (drawn, sent)
    }
}
