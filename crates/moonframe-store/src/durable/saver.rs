//! The saving side: edits wait in memory until the writer's thread committed
//! them, and a failed commit leaves them there for [`DurableHandle::retry`].

use {
    super::{Error, Kept},
    crate::{
        Table, json,
        writer::{Rows, write_rows},
    },
    moonframe_core::{Data, Persist, PrefixReader},
    rusqlite::{Connection, TransactionBehavior},
    std::{
        collections::BTreeMap,
        sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
        thread,
    },
};

/// Whether every edit is on the disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveStatus {
    /// Every edit is committed.
    Saved,
    Saving,
    /// The last commit failed. Its edits, and any made since, are in memory
    /// only, and nothing tries again before [`DurableHandle::retry`].
    Failed {
        reason: String,
    },
}

/// What a workspace keeps its state in. Reads answer from memory; saves are
/// queued for the writer's thread. `flush` does not wait, as it is called on
/// the window's thread: [`DurableHandle::finish`] says when all is saved.
pub struct DurablePersist(Arc<Client>);

/// Follows and steers the saving, from any thread. No call waits for the disk.
#[derive(Clone)]
pub struct DurableHandle(Arc<Client>);

/// Dropped with the last [`DurablePersist`] or [`DurableHandle`], when nobody
/// is left to retry: the thread then saves what it can and ends.
struct Client(Arc<Shared>);

type OnChange = Arc<dyn Fn(&SaveStatus) + Send + Sync>;
type OnFinish = Box<dyn FnOnce(SaveStatus) + Send>;

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    /// The latest of each row, saved or not.
    kept: Kept,
    /// The latest edit of each row not known to be committed.
    pending: BTreeMap<(Table, String), Edit>,
    /// Counts edits, so that a commit clears only those it wrote.
    generation: u64,
    failed: Option<String>,
    phase: Phase,
    on_change: Vec<OnChange>,
    on_finish: Vec<OnFinish>,
}

#[derive(Clone)]
struct Edit {
    generation: u64,
    /// `None` deletes the row.
    value: Option<Arc<Data>>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Open,
    /// Closes once nothing is pending, or opens again when a commit fails.
    Finishing,
    /// Closes once nothing is pending, or a commit failed.
    Abandoned,
    /// Takes no more edits; the connection is about to close.
    Closing,
    Closed,
}

impl State {
    fn status(&self) -> SaveStatus {
        if let Some(reason) = &self.failed {
            return SaveStatus::Failed {
                reason: reason.clone(),
            };
        }
        if self.pending.is_empty() {
            SaveStatus::Saved
        } else {
            SaveStatus::Saving
        }
    }

    fn takes_edits(&self) -> bool {
        !matches!(self.phase, Phase::Closing | Phase::Closed)
    }

    fn edit(&mut self, row: (Table, String), value: Option<Arc<Data>>) {
        self.generation += 1;
        match &value {
            Some(value) => self.kept.insert(row.clone(), Arc::clone(value)),
            None => self.kept.remove(&row),
        };
        let generation = self.generation;
        self.pending.insert(row, Edit { generation, value });
    }

    fn with_prefix(&self, prefix: &str) -> Vec<(String, Arc<Data>)> {
        self.kept
            .range((Table::State, prefix.to_owned())..)
            .take_while(|((table, key), _)| *table == Table::State && key.starts_with(prefix))
            .map(|((_, key), value)| (key.clone(), Arc::clone(value)))
            .collect()
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, table: Table, key: &str) -> Option<Arc<Data>> {
        self.state().kept.get(&(table, key.to_owned())).cloned()
    }

    fn states_with_prefix(&self, prefix: &str) -> BTreeMap<String, Data> {
        // Copied with the lock released, as the window may want it.
        let found = self.state().with_prefix(prefix);
        found
            .into_iter()
            .map(|(key, value)| (key, Data::clone(&value)))
            .collect()
    }

    fn set(&self, table: Table, key: &str, value: &Data) {
        // A workspace saves each state it restored once more.
        if self.get(table, key).is_some_and(|kept| *kept == *value) {
            return;
        }
        let value = Arc::new(value.clone());
        let mut state = self.state();
        if !state.takes_edits() {
            tracing::warn!("`{key}` changed after the store closed, and is not saved");
            return;
        }
        state.edit((table, key.to_owned()), Some(value));
        drop(state);
        self.wake.notify_one();
    }

    fn forget(&self, prefix: &str) {
        let mut state = self.state();
        if !state.takes_edits() {
            return;
        }
        for (key, _) in state.with_prefix(prefix) {
            state.edit((Table::State, key), None);
        }
        drop(state);
        self.wake.notify_one();
    }

    /// Waits for edits to commit, or `None` once it is time to close.
    fn next(&self) -> Option<BTreeMap<(Table, String), Edit>> {
        let mut state = self.state();
        loop {
            let idle = state.pending.is_empty();
            let done = match state.phase {
                Phase::Open => false,
                Phase::Finishing => idle,
                Phase::Abandoned => idle || state.failed.is_some(),
                Phase::Closing | Phase::Closed => true,
            };
            if done {
                state.phase = Phase::Closing;
                return None;
            }
            if !idle && state.failed.is_none() {
                return Some(state.pending.clone());
            }
            state = self
                .wake
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Notes how committing `batch` went, and returns whoever a failure
    /// keeps from closing.
    fn settle(
        &self,
        batch: &BTreeMap<(Table, String), Edit>,
        outcome: rusqlite::Result<()>,
    ) -> Vec<OnFinish> {
        let mut state = self.state();
        if let Err(error) = outcome {
            tracing::warn!("cannot save state: {error}");
            // Nothing is left to retry once discarded.
            if !state.pending.is_empty() {
                state.failed = Some(error.to_string());
            }
            if state.phase != Phase::Finishing {
                return Vec::new();
            }
            state.phase = Phase::Open;
            return std::mem::take(&mut state.on_finish);
        }
        state.pending.retain(|row, edit| {
            batch
                .get(row)
                .is_none_or(|saved| saved.generation != edit.generation)
        });
        Vec::new()
    }

    /// Tells the subscribers when the status is not the one last `told`.
    fn tell(&self, told: &mut SaveStatus) {
        let state = self.state();
        let status = state.status();
        if status == *told {
            return;
        }
        let listeners = state.on_change.clone();
        drop(state);
        for listener in listeners {
            listener(&status);
        }
        *told = status;
    }

    fn run(&self, mut connection: Connection) {
        let mut told = SaveStatus::Saved;
        while let Some(batch) = self.next() {
            self.tell(&mut told);
            let outcome = commit(&mut connection, &batch);
            let kept_open = self.settle(&batch, outcome);
            self.tell(&mut told);
            for finished in kept_open {
                finished(told.clone());
            }
        }
        // Closed before anyone hears so, for who removes or reopens the file.
        drop(connection);
        self.tell(&mut told);
        let mut state = self.state();
        state.phase = Phase::Closed;
        state.on_change.clear();
        let finished = std::mem::take(&mut state.on_finish);
        let status = state.status();
        drop(state);
        for finished in finished {
            finished(status.clone());
        }
    }
}

fn commit(
    connection: &mut Connection,
    batch: &BTreeMap<(Table, String), Edit>,
) -> rusqlite::Result<()> {
    let rows: Rows = batch
        .iter()
        .map(|(row, edit)| (row.clone(), edit.value.as_deref().map(json::to_text)))
        .collect();
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    write_rows(&transaction, &[], &rows)?;
    transaction.commit()
}

impl Drop for Client {
    fn drop(&mut self) {
        let mut state = self.0.state();
        if state.takes_edits() {
            state.phase = Phase::Abandoned;
            state.failed = None;
        }
        drop(state);
        self.0.wake.notify_one();
    }
}

impl DurablePersist {
    pub(super) fn start(connection: Connection, kept: Kept) -> Result<Self, Error> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                kept,
                ..State::default()
            }),
            wake: Condvar::new(),
        });
        let worker = Arc::clone(&shared);
        thread::Builder::new()
            .name("state-writer".into())
            .spawn(move || worker.run(connection))
            .map_err(crate::Error::Thread)?;
        Ok(Self(Arc::new(Client(shared))))
    }

    pub fn handle(&self) -> DurableHandle {
        DurableHandle(Arc::clone(&self.0))
    }
}

impl DurableHandle {
    /// An edit shows here as soon as the workspace saved it.
    pub fn status(&self) -> SaveStatus {
        self.0.0.state().status()
    }

    /// Calls `callback` on the writer's thread when the status changes, until
    /// the store closes. It is not told the status now, so ask for
    /// [`Self::status`] after subscribing. It must not own a handle, which
    /// would keep the store open.
    pub fn subscribe(&self, callback: impl Fn(&SaveStatus) + Send + Sync + 'static) {
        let mut state = self.0.0.state();
        if state.phase != Phase::Closed {
            state.on_change.push(Arc::new(callback));
        }
    }

    /// Tries a failed save again, with every edit made since.
    pub fn retry(&self) {
        self.0.0.state().failed = None;
        self.0.0.wake.notify_one();
    }

    /// Drops the edits not saved and closes the store, for a person who quits
    /// without them. A commit under way still lands whole. The workspace
    /// still shows the edits, so it must close too.
    pub fn discard(&self) {
        let mut state = self.0.0.state();
        if !state.takes_edits() {
            return;
        }
        state.pending.clear();
        state.failed = None;
        state.phase = Phase::Closing;
        drop(state);
        self.0.0.wake.notify_one();
    }

    /// Saves what is left, trying a failed save once more, and closes the
    /// store. Flush the workspace first: that queues its edits. `callback`
    /// runs on the writer's thread, or here when the store is closed already:
    /// with `Saved` once it is closed, or with `Failed` and the store open as
    /// before, to finish again, [`Self::retry`] or [`Self::discard`].
    pub fn finish(&self, callback: impl FnOnce(SaveStatus) + Send + 'static) {
        let mut state = self.0.0.state();
        if state.phase == Phase::Closed {
            let status = state.status();
            drop(state);
            callback(status);
            return;
        }
        state.on_finish.push(Box::new(callback));
        if state.takes_edits() {
            state.phase = Phase::Finishing;
            state.failed = None;
        }
        drop(state);
        self.0.0.wake.notify_one();
    }
}

impl Persist for DurablePersist {
    fn state(&self, key: &str) -> Option<Data> {
        let kept = self.0.0.get(Table::State, key)?;
        Some(Data::clone(&kept))
    }

    fn states_with_prefix(&self, prefix: &str) -> BTreeMap<String, Data> {
        self.0.0.states_with_prefix(prefix)
    }

    fn prefix_reader(&self) -> Option<PrefixReader> {
        // Not the client, so that a reader kept does not hold the store open.
        let shared = Arc::clone(&self.0.0);
        Some(Box::new(move |prefix| shared.states_with_prefix(prefix)))
    }

    fn save_state(&self, key: &str, value: &Data) {
        self.0.0.set(Table::State, key, value);
    }

    fn forget_states(&self, prefix: &str) {
        self.0.0.forget(prefix);
    }

    fn topics(&self) -> BTreeMap<String, Data> {
        let state = self.0.0.state();
        let topics = state.kept.range((Table::Topics, String::new())..);
        topics
            .map(|((_, name), value)| (name.clone(), Data::clone(value)))
            .collect()
    }

    fn save_topic(&self, name: &str, value: &Data) {
        self.0.0.set(Table::Topics, name, value);
    }
}
