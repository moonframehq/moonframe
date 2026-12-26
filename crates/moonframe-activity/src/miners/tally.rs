//! One pass over the events, counting what the findings are judged on.

use {
    super::{ActionSummary, SLOW_FRAME_MS, format_date},
    crate::{Event, Via},
    std::collections::{BTreeMap, BTreeSet},
};

/// Minimum identical events within [`REPEAT_WINDOW_MS`] to flag a repeat burst.
const REPEAT_THRESHOLD: usize = 3;
/// Time window for a repeat-click / stuck-control burst.
const REPEAT_WINDOW_MS: i64 = 1_000;
/// Window after `window:launch` considered a launch ritual.
pub(super) const LAUNCH_RITUAL_WINDOW_MS: i64 = 15_000;
/// Maximum gap between consecutive actions in a 2-gram sequence.
pub(super) const SEQUENCE_WINDOW_MS: i64 = 5_000;
/// How soon after typing a dismissed palette counts as a miss.
const PALETTE_MISS_WINDOW_MS: i64 = 15_000;

/// An action by its module and message name.
pub(super) type Action = (String, String);

/// What the events come to, by action.
#[derive(Default)]
pub(super) struct Tally {
    /// The day of the first event.
    pub(super) first_date: String,
    pub(super) actions: BTreeMap<Action, ActionSummary>,
    pub(super) repeat_bursts: BTreeMap<Action, u64>,
    /// The launches each action soon followed.
    pub(super) launch_actions: BTreeMap<Action, BTreeSet<usize>>,
    /// How often the second action soon followed the first.
    pub(super) bigrams: BTreeMap<(Action, Action), u64>,
    /// How often each action could have begun a sequence.
    pub(super) action_starts: BTreeMap<Action, u64>,
    pub(super) palette: PaletteMisses,
    pub(super) agent_undos: u64,
    pub(super) agent_starts: u64,
    launch_times: Vec<i64>,
    first_seen: BTreeMap<Action, i64>,
    recent_same: BTreeMap<Action, Burst>,
    previous: Option<(i64, Action)>,
}

impl Tally {
    /// What `events`, in order, come to; nothing without any.
    pub(super) fn of(events: &[Event]) -> Option<Self> {
        let mut tally = Self {
            first_date: format_date(events.first()?.time_ms),
            ..Self::default()
        };
        for event in events {
            tally.add(event);
        }
        Some(tally)
    }

    pub(super) fn launches(&self) -> usize {
        self.launch_times.len()
    }

    /// The day `action` was first seen.
    pub(super) fn since(&self, action: &Action) -> String {
        self.first_seen
            .get(action)
            .map_or_else(|| self.first_date.clone(), |time| format_date(*time))
    }

    /// The thirty most frequent actions, the most frequent first.
    pub(super) fn top_actions(self) -> Vec<ActionSummary> {
        let mut top: Vec<ActionSummary> = self.actions.into_values().collect();
        top.sort_by(|a, b| {
            b.total
                .cmp(&a.total)
                .then_with(|| a.msg_name.cmp(&b.msg_name))
        });
        top.truncate(30);
        top
    }

    fn add(&mut self, event: &Event) {
        match event.via {
            Via::Window => return self.add_window(event),
            Via::System => return self.add_system(event),
            _ => {},
        }
        self.palette.add(event);
        let action = (event.module.clone(), event.msg_name.clone());
        self.first_seen
            .entry(action.clone())
            .or_insert(event.time_ms);
        self.summarize(event, &action);
        self.add_to_launch(event, &action);
        self.add_to_burst(event, &action);
        self.add_to_sequence(event, action);
    }

    fn add_window(&mut self, event: &Event) {
        if event.msg_name == "window:launch" {
            self.launch_times.push(event.time_ms);
            self.previous = None;
        }
    }

    fn add_system(&mut self, event: &Event) {
        match event.msg_name.as_str() {
            "acp:start" => self.agent_starts += 1,
            "acp:undo" | "acp:undone" | "history:undo" => self.agent_undos += 1,
            _ => {},
        }
    }

    fn summarize(&mut self, event: &Event, action: &Action) {
        let entry = self
            .actions
            .entry(action.clone())
            .or_insert_with(|| ActionSummary {
                module: event.module.clone(),
                msg_name: event.msg_name.clone(),
                clicks: 0,
                keys: 0,
                menus: 0,
                total: 0,
                slow_count: 0,
                max_frame_ms: 0.0,
            });
        let weight = u64::from(event.count.max(1));
        entry.total += weight;
        match event.via {
            Via::Click => entry.clicks += weight,
            Via::Key => entry.keys += weight,
            Via::Menu => entry.menus += weight,
            _ => {},
        }
        if let Some(frame_ms) = event.frame_ms.filter(|ms| *ms >= SLOW_FRAME_MS) {
            entry.slow_count += 1;
            entry.max_frame_ms = entry.max_frame_ms.max(frame_ms);
        }
    }

    /// Counts an action done soon after the most recent launch.
    fn add_to_launch(&mut self, event: &Event, action: &Action) {
        if matches!(event.via, Via::Type | Via::Scroll) {
            return;
        }
        let Some(launched_at) = self.launch_times.last() else {
            return;
        };
        if event.time_ms >= *launched_at
            && event.time_ms.saturating_sub(*launched_at) <= LAUNCH_RITUAL_WINDOW_MS
        {
            self.launch_actions
                .entry(action.clone())
                .or_default()
                .insert(self.launch_times.len() - 1);
        }
    }

    /// Counts quick repeats, but not of typing or scrolling, which come merged.
    fn add_to_burst(&mut self, event: &Event, action: &Action) {
        if !Burst::counts(event) {
            return;
        }
        let burst = self.recent_same.entry(action.clone()).or_default();
        if burst.add(event) {
            *self.repeat_bursts.entry(action.clone()).or_insert(0) += 1;
        }
    }

    /// Counts pairs of different actions, one soon after the other.
    fn add_to_sequence(&mut self, event: &Event, action: Action) {
        if !in_sequences(event) {
            return;
        }
        *self.action_starts.entry(action.clone()).or_insert(0) += 1;
        if let Some((time, previous)) = self.previous.replace((event.time_ms, action.clone()))
            && previous != action
            && event.time_ms.saturating_sub(time) <= SEQUENCE_WINDOW_MS
        {
            *self.bigrams.entry((previous, action)).or_insert(0) += 1;
        }
    }
}

/// Whether `event` is one action of a sequence of them.
pub(super) fn in_sequences(event: &Event) -> bool {
    matches!(event.via, Via::Click | Via::Key | Via::Menu | Via::Palette)
}

/// The recent times of one action, to see it repeated quickly.
#[derive(Default)]
pub(super) struct Burst(Vec<i64>);

impl Burst {
    pub(super) fn counts(event: &Event) -> bool {
        matches!(event.via, Via::Click | Via::Key | Via::Menu)
    }

    /// Adds `event`; whether it makes a burst.
    pub(super) fn add(&mut self, event: &Event) -> bool {
        self.0
            .retain(|time| event.time_ms.saturating_sub(*time) <= REPEAT_WINDOW_MS);
        self.0.push(event.time_ms);
        self.0.len() == REPEAT_THRESHOLD
    }
}

/// Palettes typed into, then dismissed without picking a command.
#[derive(Default)]
pub(super) struct PaletteMisses {
    pub(super) count: u64,
    typed_at: Option<i64>,
}

impl PaletteMisses {
    pub(super) fn add(&mut self, event: &Event) {
        if !is_palette_event(event) {
            return;
        }
        if event.via == Via::Type {
            self.typed_at = Some(event.time_ms);
            return;
        }
        let typed_at = self.typed_at.take();
        let dismissed = matches!(
            event.msg_name.as_str(),
            "escape" | "dismiss" | "close" | "cancel"
        );
        if dismissed
            && typed_at.is_some_and(|at| event.time_ms.saturating_sub(at) <= PALETTE_MISS_WINDOW_MS)
        {
            self.count += 1;
        }
    }
}

fn is_palette_event(event: &Event) -> bool {
    event.module.contains("palette")
        || event
            .instance
            .as_deref()
            .is_some_and(|i| i.contains("palette"))
        || event.via == Via::Palette
}
