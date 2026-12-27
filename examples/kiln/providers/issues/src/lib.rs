//! Kiln's issue board: SAMPLE data, simulated here. Agents pick issues up
//! from Todo, take them through planning, editing, testing and a pull
//! request, and finish them.
//!
//! Publishes `app.issues`:
//!   columns  by id (backlog, todo, progress, done): { count, urgent_first,
//!            cards }, the first cards of each:
//!            { id, title, label (feature, bug, improvement), priority,
//!              owner (1 to 8), phase and step (1 to 4) and sandboxes in
//!              progress, added and removed once done }
//!   labels   the labels shown, by name
//!   urgent   whether only urgent issues show
//!
//! Hears: { label } (show or hide it), { urgent = true } (toggles),
//! { add = column }, { sort = column }, { move = id, column }.

wit_bindgen::generate!({ path: "wit/provider.wit", world: "provider" });

use std::{
    cell::RefCell,
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Map, Value, json};

const COLUMNS: [&str; 4] = ["backlog", "todo", "progress", "done"];
const TODO: usize = 1;
const PROGRESS: usize = 2;
const DONE: usize = 3;
/// Issues in each column at launch.
const START: [usize; 4] = [64, 122, 38, 231];
/// Cards published of each column, where the agents work, and how deep they
/// reach into Todo.
const CARDS: usize = 16;
const REACH: usize = 9;
/// Finished issues kept.
const KEPT: usize = 400;
const LABELS: [&str; 3] = ["feature", "bug", "improvement"];
const PRIORITIES: [&str; 4] = ["low", "medium", "high", "urgent"];
const PHASES: [&str; 4] = ["Planning", "Editing", "Testing", "Opening PR"];

/// Titles with their label, by its place in `LABELS`.
#[rustfmt::skip]
const TITLES: &[(&str, usize)] = &[
    ("Add search to command menu", 0), ("Stream logs to the browser", 0),
    ("Split checkout into steps", 2), ("Duplicate push notifications", 1),
    ("Drop unused feature flags", 2), ("Saved views per user", 0),
    ("Session expires mid-upload", 1), ("Audit unused permissions", 2),
    ("Tooltips clipped in sidebar", 1), ("Pin dependencies in CI", 2),
    ("Export invoices as CSV", 0), ("Share links with expiry", 0),
    ("Preview links for pull requests", 0), ("Add tracing to workers", 0),
    ("Fix contrast in light theme", 1), ("Virtualize the activity feed", 2),
    ("Usage alerts at 80% and 100%", 0), ("Add API for custom fields", 0),
    ("Keyboard shortcuts for inbox", 0), ("Flaky test in billing webhooks", 1),
    ("Back off on 429 responses", 2), ("Bulk invite from CSV", 0),
    ("Webhook logs page", 0), ("Wrong total on annual plans", 1),
    ("Migrate sessions to Redis", 2), ("Rewrite onboarding checklist", 2),
    ("Add SSO for enterprise plans", 0), ("Validate webhook signatures", 0),
    ("Memory leak in image resizer", 1), ("Throttle autosave requests", 2),
    ("Show diff before restore", 0), ("Shard the test suite in CI", 2),
    ("Cache permissions per request", 2), ("Rotate signing keys nightly", 2),
    ("Fix N+1 in project list", 1), ("Timezone bug in weekly digest", 1),
    ("Localize dates in exports", 2), ("Compress uploads before storage", 2),
    ("Add health check endpoint", 0), ("Soft delete for workspaces", 0),
    ("Move cron jobs to the queue", 2), ("Undo for bulk edits", 0),
    ("Avatar upload fails on Safari", 1), ("Trim cold start of the API", 2),
    ("Retry failed exports", 0), ("Scroll jumps in long threads", 1),
];

struct Issues;

struct Random(u64);

impl Random {
    /// An integer in `[0, below)` (SplitMix64).
    fn below(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % below.max(1) as u64) as usize
    }
}

struct Issue {
    number: usize,
    title: &'static str,
    label: usize,
    priority: usize,
    owner: usize,
    phase: usize,
    sandboxes: usize,
    added: usize,
    removed: usize,
}

impl Issue {
    fn card(&self, column: usize) -> Value {
        let mut card = json!({
            "id": self.id(),
            "title": self.title,
            "label": LABELS[self.label],
            "priority": PRIORITIES[self.priority],
            "owner": self.owner + 1,
        });
        if column == PROGRESS {
            card["phase"] = PHASES[self.phase].into();
            card["step"] = (self.phase + 1).into();
            card["sandboxes"] = self.sandboxes.into();
        }
        if column == DONE {
            card["added"] = self.added.into();
            card["removed"] = self.removed.into();
        }
        card
    }

    fn id(&self) -> String {
        format!("ENG-{}", self.number)
    }
}

struct State {
    random: Random,
    columns: [Vec<Issue>; 4],
    sorted: [bool; 4],
    hidden: [bool; 3],
    urgent: bool,
    /// The next issue's number, and its place in `TITLES`.
    number: usize,
    title: usize,
    ticks: usize,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

impl State {
    fn new(seed: u64) -> Self {
        let mut state = Self {
            random: Random(seed),
            columns: [const { Vec::new() }; 4],
            sorted: [false; 4],
            hidden: [false; 3],
            urgent: false,
            number: 2147,
            title: 0,
            ticks: 0,
        };
        for column in [TODO, PROGRESS, DONE, 0] {
            for _ in 0..START[column] {
                let mut issue = state.issue();
                if column == PROGRESS {
                    issue.phase = state.random.below(PHASES.len());
                }
                state.columns[column].push(issue);
            }
        }
        state
    }

    fn issue(&mut self) -> Issue {
        let (title, label) = TITLES[self.title % TITLES.len()];
        self.title += 1;
        self.number += 1 + self.random.below(3);
        Issue {
            number: self.number,
            title,
            label,
            priority: [0, 0, 1, 1, 1, 2, 2, 3][self.random.below(8)],
            owner: self.random.below(8),
            phase: 0,
            sandboxes: 8 + self.random.below(20),
            added: 24 + self.random.below(300),
            removed: 8 + self.random.below(90),
        }
    }

    /// A little work on the issues in progress, then one picked up or one
    /// finished, in turn. None is picked up while too many are in progress.
    fn advance(&mut self) {
        self.ticks += 1;
        for _ in 0..2 {
            let index = self.random.below(CARDS);
            let more = self.random.below(5);
            if let Some(issue) = self.columns[PROGRESS].get_mut(index) {
                issue.phase = (issue.phase + 1).min(PHASES.len() - 1);
                issue.sandboxes = (issue.sandboxes + more).saturating_sub(2).max(1);
            }
        }
        let room = self.columns[PROGRESS].len() <= START[PROGRESS];
        if room && self.ticks.is_multiple_of(2) {
            let index = self.random.below(REACH.min(self.columns[TODO].len()));
            self.shift(TODO, index, PROGRESS);
            let issue = self.issue();
            self.columns[TODO].push(issue);
            return;
        }
        let ready = self.columns[PROGRESS]
            .iter()
            .take(CARDS)
            .rposition(|issue| issue.phase + 1 == PHASES.len());
        if let Some(index) = ready {
            self.shift(PROGRESS, index, DONE);
        }
    }

    /// Moves an issue to the top of another column.
    fn shift(&mut self, from: usize, index: usize, to: usize) {
        if from == to || index >= self.columns[from].len() {
            return;
        }
        let mut issue = self.columns[from].remove(index);
        issue.phase = 0;
        self.columns[to].insert(0, issue);
        self.columns[DONE].truncate(KEPT);
    }

    fn out(&self) -> String {
        let mut columns = Map::new();
        for (column, issues) in self.columns.iter().enumerate() {
            let mut shown: Vec<&Issue> = issues
                .iter()
                .filter(|issue| !self.hidden[issue.label])
                .filter(|issue| !self.urgent || issue.priority + 1 == PRIORITIES.len())
                .collect();
            if self.sorted[column] {
                shown.sort_by_key(|issue| std::cmp::Reverse(issue.priority));
            }
            let cards: Vec<Value> = shown
                .iter()
                .take(CARDS)
                .map(|issue| issue.card(column))
                .collect();
            let entry = json!({
                "count": shown.len(),
                "urgent_first": self.sorted[column],
                "cards": cards,
            });
            columns.insert(COLUMNS[column].into(), entry);
        }
        let labels: Map<String, Value> = LABELS
            .iter()
            .zip(self.hidden)
            .map(|(label, hidden)| ((*label).to_owned(), (!hidden).into()))
            .collect();
        json!({ "columns": columns, "labels": labels, "urgent": self.urgent }).to_string()
    }

    fn receive(&mut self, message: &Value) {
        let text = |key: &str| message.get(key).and_then(Value::as_str);
        let column = |key: &str| {
            let id = text(key)?;
            COLUMNS.iter().position(|column| *column == id)
        };
        if let Some(index) =
            text("label").and_then(|id| LABELS.iter().position(|label| *label == id))
        {
            self.hidden[index] = !self.hidden[index];
        }
        if message.get("urgent").is_some() {
            self.urgent = !self.urgent;
        }
        if let Some(column) = column("sort") {
            self.sorted[column] = !self.sorted[column];
        }
        if let Some(column) = column("add") {
            let issue = self.issue();
            self.columns[column].insert(0, issue);
        }
        let Some((id, to)) = text("move").zip(column("column")) else {
            return;
        };
        let found = self.columns.iter().enumerate().find_map(|(from, issues)| {
            Some((from, issues.iter().position(|issue| issue.id() == id)?))
        });
        if let Some((from, index)) = found {
            self.shift(from, index, to);
        }
    }
}

impl Guest for Issues {
    fn start(_settings: String) -> Result<(), String> {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        STATE.with_borrow_mut(|state| *state = Some(State::new(seed)));
        Ok(())
    }

    fn tick() -> Option<String> {
        STATE.with_borrow_mut(|state| {
            let state = state.as_mut()?;
            state.advance();
            Some(state.out())
        })
    }

    fn receive(message: String) -> Option<String> {
        STATE.with_borrow_mut(|state| {
            let state = state.as_mut()?;
            if let Ok(message) = serde_json::from_str::<Value>(&message) {
                state.receive(&message);
            }
            Some(state.out())
        })
    }
}

export!(Issues);

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(state: &State) -> Value {
        serde_json::from_str(&state.out()).unwrap()
    }

    #[test]
    fn issues_flow_to_done_and_todo_refills() {
        let mut state = State::new(7);
        for _ in 0..200 {
            state.advance();
        }
        assert_eq!(state.columns[TODO].len(), START[TODO]);
        assert!(state.columns[DONE].len() > START[DONE]);
        assert!(state.columns[PROGRESS].len().abs_diff(START[PROGRESS]) < 20);
    }

    #[test]
    fn progress_stays_level_however_long_it_runs() {
        let mut state = State::new(7);
        for _ in 0..30_000 {
            state.advance();
            let progress = state.columns[PROGRESS].len();
            assert!(progress.abs_diff(START[PROGRESS]) < 8, "{progress}");
        }
        assert_eq!(state.columns[TODO].len(), START[TODO]);
    }

    #[test]
    fn a_card_moves_where_it_is_dropped() {
        let mut state = State::new(7);
        let id = shown(&state)["columns"]["todo"]["cards"][3]["id"].clone();
        state.receive(&json!({ "move": id, "column": "done" }));
        assert_eq!(shown(&state)["columns"]["done"]["cards"][0]["id"], id);
        assert_eq!(state.columns[TODO].len(), START[TODO] - 1);
    }

    #[test]
    fn a_hidden_label_leaves_the_board() {
        let mut state = State::new(7);
        state.receive(&json!({ "label": "bug" }));
        let out = shown(&state);
        let cards = out["columns"]["todo"]["cards"].as_array().unwrap();
        assert!(cards.iter().all(|card| card["label"] != "bug"));
    }
}
