//! An opt-in per-instance timeline, redraw-storm counter, and shallow
//! top-level state-key diff tracker. No state values, message bodies or row
//! values are stored. Reading or enabling it never schedules work or
//! invalidates the view, and disabling it releases all buffers immediately.

// keep-sorted start
pub mod causal;
mod state_diff;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
// keep-sorted end

use {
    crate::{
        Data, RedrawSummary, Slot, ViewCause, Workspace,
        module::Reads,
        perf::{ProviderInput, ProviderRevision},
        view_cause_kind,
        workspace::{Versions, render::BUILT},
    },
    std::{
        collections::{BTreeMap, VecDeque},
        time::{Duration, Instant},
    },
};

const CAPACITY: usize = 128;
const MAX_INPUT_KEYS: usize = 64;
const MAX_NAME_BYTES: usize = 256;
const TOP_LIMIT: usize = 16;

fn known_app_key(name: &str) -> bool {
    BUILT.contains(&name) || name == "files"
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewWork {
    Update,
    Draw(ViewCause),
}

#[derive(Clone, Debug)]
pub struct ViewSample {
    /// Last native input revision for a specific app-key cache miss.
    /// None for updates, other causes and unversioned topics.
    pub source_revision: Option<ProviderRevision>,
    pub work: ViewWork,
    pub elapsed: Duration,
    /// Whether the call completed without an update or view error.
    pub succeeded: bool,
}

#[derive(Default)]
pub(super) struct History {
    pub(super) chain: causal::Chain,
    samples: VecDeque<ViewSample>,
    inputs: Vec<(String, ProviderInput)>,
    updates: u64,
    draws: u64,
    row_refreshes: u64,
    unchanged_updates: u64,
    unknown_state_updates: u64,
    pending_updates: u64,
    by_cause: BTreeMap<&'static str, u64>,
    input_counts: BTreeMap<String, u64>,
    overflow_input_count: u64,
    state_diff: state_diff::StateDiffTracker,
}

impl History {
    /// Freeze only direct, versioned dependencies of this full evaluation.
    /// An all-keys read cannot establish which provider produced the content.
    pub(super) fn built(&mut self, reads: &Reads, versions: &Versions) {
        self.inputs.clear();
        if let Reads::Keys(keys) = reads {
            self.inputs.extend(keys.iter().filter_map(|key| {
                let revision = versions.sources.get(key)?;
                (!BUILT.contains(&key.as_str())).then(|| (key.clone(), *revision))
            }));
        }
    }

    pub(super) fn seed_state(&mut self, state: &Data) {
        self.state_diff.seed(state);
        self.pending_updates = 0;
    }

    pub(super) fn reloaded(&mut self, state: Option<Data>) {
        self.chain.reset();
        self.pending_updates = 0;
        if let Some(state) = state {
            self.seed_state(&state);
        } else {
            self.state_diff.unseed();
        }
    }

    pub(super) fn lost_state(&mut self) {
        self.unknown_state_updates += std::mem::take(&mut self.pending_updates);
        self.state_diff.unseed();
    }

    pub(super) fn has_pending_updates(&self) -> bool {
        self.pending_updates > 0
    }

    pub(super) fn observe_state(&mut self, state: &Data) {
        let pending = std::mem::take(&mut self.pending_updates);
        let outcome = self.state_diff.observe(state);
        self.chain.changed = match outcome {
            state_diff::ObserveOutcome::Unknown => None,
            _ if self.state_diff.is_incomplete() => None,
            _ => Some(self.state_diff.last_changed_count()),
        };
        match outcome {
            state_diff::ObserveOutcome::Changed => {},
            state_diff::ObserveOutcome::Unchanged => {
                self.unchanged_updates += pending;
            },
            state_diff::ObserveOutcome::Unknown => {
                self.unknown_state_updates += pending;
            },
        }
    }

    pub(super) fn record(
        &mut self,
        start: Instant,
        work: ViewWork,
        succeeded: bool,
        source_revision: Option<ProviderRevision>,
    ) {
        match &work {
            ViewWork::Update => {
                self.updates += 1;
                if succeeded {
                    self.pending_updates += 1;
                } else {
                    self.lost_state();
                }
            },
            ViewWork::Draw(cause) => {
                if matches!(cause, ViewCause::Rows) {
                    self.row_refreshes += 1;
                } else {
                    self.draws += 1;
                }
                *self.by_cause.entry(view_cause_kind(cause)).or_insert(0) += 1;
                if let ViewCause::App { key, .. } = cause {
                    if let Some(count) = self.input_counts.get_mut(key) {
                        *count += 1;
                    } else if key.len() <= MAX_NAME_BYTES
                        && self.input_counts.len() < MAX_INPUT_KEYS
                    {
                        self.input_counts.insert(key.clone(), 1);
                    } else {
                        self.overflow_input_count += 1;
                    }
                }
            },
        }
        let elapsed = start.elapsed();
        if self.samples.len() == CAPACITY {
            self.samples.pop_front();
        }
        self.samples.push_back(ViewSample {
            source_revision,
            work,
            elapsed,
            succeeded,
        });
    }

    fn summary(&self, include_private: bool) -> RedrawSummary {
        let by_cause: BTreeMap<String, u64> = self
            .by_cause
            .iter()
            .map(|(&kind, &count)| (kind.to_owned(), count))
            .collect();

        let mut folded_inputs: BTreeMap<String, u64> = BTreeMap::new();
        for (key, &count) in &self.input_counts {
            let label = if include_private || known_app_key(key) {
                key.as_str()
            } else {
                "<private>"
            };
            *folded_inputs.entry(label.to_owned()).or_insert(0) += count;
        }
        if self.overflow_input_count > 0 {
            let label = if include_private {
                "<other>"
            } else {
                "<private>"
            };
            *folded_inputs.entry(label.to_owned()).or_insert(0) += self.overflow_input_count;
        }
        let mut top_invalidating_inputs: Vec<(String, u64)> = folded_inputs.into_iter().collect();
        top_invalidating_inputs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top_invalidating_inputs.truncate(TOP_LIMIT);

        let changed_key_count = self.state_diff.distinct_changed_key_count();
        let last_changed_key_count = self.state_diff.last_changed_count();
        let (changed_state_keys, last_changed_state_keys, state_keys_redacted) = if include_private
        {
            (
                self.state_diff.top_changed_keys(TOP_LIMIT),
                self.state_diff.last_changed_keys().to_vec(),
                false,
            )
        } else {
            (
                Vec::new(),
                Vec::new(),
                changed_key_count > 0 || self.state_diff.has_state_changes(),
            )
        };

        RedrawSummary {
            updates: self.updates,
            draws: self.draws,
            row_refreshes: self.row_refreshes,
            unchanged_updates: self.unchanged_updates,
            unknown_state_updates: self.unknown_state_updates,
            state_diff_incomplete: self.state_diff.is_incomplete(),
            by_cause,
            top_invalidating_inputs,
            changed_state_keys,
            last_changed_state_keys,
            changed_key_count,
            last_changed_key_count,
            state_keys_redacted,
        }
    }
}

impl Workspace {
    /// Start a fresh trace for one mounted instance, or release its buffer.
    /// Returns false for an unknown instance. Unmounting drops the trace.
    pub fn trace_view(&mut self, owner: &str, enabled: bool) -> bool {
        let mut trace = enabled.then(Box::<History>::default);
        if let Some(history) = &mut trace {
            history.chain.attach(&mut self.trace);
        }
        let Some(slot) = self.slot_mut(owner) else {
            return false;
        };
        if let Some(history) = &mut trace
            && let Some(Ok(state)) = slot.state()
        {
            history.seed_state(&state);
        }
        slot.history = trace;
        true
    }
}

impl Slot {
    /// Up to 128 recent update and draw attempts, oldest first.
    pub fn view_history(&self) -> impl Iterator<Item = &ViewSample> {
        self.history
            .iter()
            .flat_map(|history| history.samples.iter())
    }

    /// Bounded redraw-storm counters and top-level state-key diff summary for
    /// this slot while `Workspace::trace_view(owner, true)` is active; `None`
    /// when tracing is off.
    pub fn redraw_summary(&self, include_private: bool) -> Option<RedrawSummary> {
        self.history
            .as_ref()
            .map(|history| history.summary(include_private))
    }

    /// The revision of a direct provider input at the last successful full
    /// view build while tracing. Cache hits and list refills retain that build.
    /// This identifies a dependency, not a particular row or a painted frame.
    pub fn drawn_input(&self, key: &str) -> Option<ProviderInput> {
        self.drawn.as_ref()?;
        self.history
            .as_ref()?
            .inputs
            .iter()
            .find_map(|(name, revision)| (name == key).then_some(*revision))
    }
}
