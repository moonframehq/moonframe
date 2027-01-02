//! Whether what people change in a received window is there when they open it
//! again, for a window exported as an app of its own: `moonframe-player
//! --check`. It plays a few launches over one store. In each it uses the
//! window's controls as a person would, closes it, and compares what its
//! parts hold with what the store has and the next launch shows.
//!
//! A first view that draws says little of this. What no control reached is
//! not told: [`Report::exercised`] names the parts that were edited.

mod compare;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

use {
    crate::{
        Data, Input, Persist, Roots, SHELL, WindowState, Workspace,
        persist::state_key,
        received,
        view_access::{Acting, ViewAct, ViewNode},
    },
    compare::{lost, same},
    std::{
        collections::{BTreeMap, BTreeSet},
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
};

/// How many controls each launch uses: a few, so that little happens between
/// an edit and the close, then as many as most windows have.
const LAUNCHES: [usize; 3] = [4, 24, 96];
/// No launch uses another control after this long in all.
const LONGEST: Duration = Duration::from_secs(10);
/// The most problems told.
const MOST: usize = 20;
/// Words a number field takes too.
const TYPED: &str = "6";
/// As large as Simple opens a window.
const SIZE: (u32, u32) = (1180, 760);

/// Why the window should not be exported, for its creator.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Problem {
    pub message: String,
    /// The window's file (`components/list.luau`), or a shipped component.
    pub location: Option<String>,
    pub fix: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub problems: Vec<Problem>,
    /// The parts edited and restored, as `#shown/record-views#deals`.
    pub exercised: Vec<String>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }

    fn tell(&mut self, message: impl Into<String>, location: Option<String>, fix: Option<&str>) {
        let problem = Problem {
            message: message.into(),
            location,
            fix: fix.map(str::to_owned),
        };
        if self.problems.len() < MOST && !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }
}

/// Checks the received window the shell of `roots` mounts. `open` opens the
/// one store again for each launch, after the last is closed: each time it
/// must have all that was saved before. `capabilities` are the host's.
pub fn check(
    roots: &Roots,
    capabilities: &BTreeMap<String, bool>,
    open: &mut dyn FnMut() -> Result<Box<dyn Persist>, String>,
) -> Report {
    let mut run = Run {
        report: Report::default(),
        used: BTreeMap::new(),
        first: BTreeMap::new(),
        edited: BTreeSet::new(),
        until: Instant::now() + LONGEST,
    };
    // What the last launch left, which the next must start from.
    let mut before = BTreeMap::new();
    let mut name = String::new();
    for (launch, controls) in LAUNCHES.into_iter().chain([0]).enumerate() {
        let store = match open() {
            Ok(store) => store,
            Err(reason) => {
                let message = format!("its records could not be opened: {reason}");
                run.report.tell(message, None, None);
                return run.report;
            },
        };
        run.stored(&*store, &before);
        let dark = launch % 2 == 1;
        let mut ws =
            Workspace::open_for_window(roots.clone(), dark, Some(store), capabilities.clone());
        ws.set_window(WindowState {
            size: Some(SIZE),
            ..WindowState::default()
        });
        let Some(window) = Window::find(&ws) else {
            run.problems(&ws, None);
            if run.report.ok() {
                run.report.tell("the window did not open", None, None);
            }
            return run.report;
        };
        run.problems(&ws, Some(&window));
        run.restored(&ws, &window, &before);
        run.edit(&mut ws, &window, controls);
        ws.flush();
        run.problems(&ws, Some(&window));
        before = window.states(&ws);
        // Last: it runs each `init` again.
        run.kept(&ws, &window, &mut before);
        name = window.name;
    }
    let edited = run.edited.iter().filter_map(|key| key.strip_prefix(&name));
    run.report.exercised = edited.map(str::to_owned).collect();
    run.report
}

/// The mounted copy the shell draws, `received:app#shown`.
struct Window {
    copy: String,
    /// The mod it is a copy of.
    name: String,
    /// Where its own files are. What is elsewhere came with the app.
    folder: Option<PathBuf>,
}

impl Window {
    fn find(ws: &Workspace) -> Option<Self> {
        let copy = ws
            .instance_keys()
            .find(|key| received::home(key) == Some(*key))?
            .to_owned();
        let name = copy.split_once('#').map_or(&*copy, |(name, _)| name);
        let source = ws.slot(&copy)?.source();
        Some(Self {
            name: name.to_owned(),
            folder: source.and_then(Path::parent).map(Path::to_owned),
            copy,
        })
    }

    /// What its parts hold, by key.
    fn states(&self, ws: &Workspace) -> BTreeMap<String, Data> {
        let states = ws.states_or_nil(&self.name).into_iter();
        states
            .map(|(part, state)| (format!("{}{part}", self.name), state))
            .collect()
    }

    fn owns(&self, source: Option<&Path>) -> bool {
        let folder = self.folder.as_deref();
        source
            .zip(folder)
            .is_some_and(|(source, folder)| source.starts_with(folder))
    }

    /// Where the module `key` is written, as its creator knows it.
    fn location(&self, source: Option<&Path>, key: &str) -> Option<String> {
        if let Some((source, folder)) = source.zip(self.folder.as_deref())
            && let Ok(file) = source.strip_prefix(folder)
        {
            let parts: Vec<_> = file.iter().map(|part| part.to_string_lossy()).collect();
            return Some(parts.join("/"));
        }
        (key != SHELL).then(|| key.strip_prefix(&self.name).unwrap_or(key).to_owned())
    }
}

struct Run {
    report: Report,
    /// The names each control was used under, in any launch. One that counts
    /// has a new one each time.
    used: BTreeMap<String, BTreeSet<String>>,
    /// What each part held as it first showed.
    first: BTreeMap<String, Data>,
    /// The parts an edit changed.
    edited: BTreeSet<String>,
    until: Instant,
}

impl Run {
    fn problems(&mut self, ws: &Workspace, window: Option<&Window>) {
        for (name, error) in ws.problems() {
            let source = ws.slot(name).and_then(|slot| slot.source());
            let location = window.and_then(|window| window.location(source, name));
            self.report.tell(error.to_string(), location, None);
        }
    }

    /// Whether the store has what the last launch left.
    fn stored(&mut self, store: &dyn Persist, before: &BTreeMap<String, Data>) {
        for (key, state) in before {
            let saved = store.state(&state_key(key)).unwrap_or(Data::Nil);
            if !same(&saved, state) {
                let part = Some(key.clone());
                self.report
                    .tell("what it held was not saved as it was", part, None);
            }
        }
    }

    /// Whether the window's own parts start from it. Those it uses may show
    /// some things anew, as a list does its selection.
    fn restored(&mut self, ws: &Workspace, window: &Window, before: &BTreeMap<String, Data>) {
        let now = window.states(ws);
        for (key, edited) in before {
            let source = ws.slot(key).and_then(|slot| slot.source());
            let (Some(first), Some(now)) = (self.first.get(key), now.get(key)) else {
                continue;
            };
            if !window.owns(source) {
                continue;
            }
            let Some(path) = lost(first, edited, now) else {
                continue;
            };
            let message = if path.is_empty() {
                "what was changed here was gone when the app was opened again".to_owned()
            } else {
                format!("what was changed in `{path}` was gone when the app was opened again")
            };
            self.report.tell(
                message,
                window.location(source, key),
                Some(
                    "Keep what `init` gets as `previous`, and only fill in the fields it lacks. \
                     What should start over at each launch goes in a field directly in the state",
                ),
            );
        }
    }

    /// Uses up to `most` controls no launch used yet, those that another
    /// brought included, and those used the least first.
    fn edit(&mut self, ws: &mut Workspace, window: &Window, most: usize) {
        self.look(ws, window);
        for _ in 0..most {
            if Instant::now() > self.until {
                return;
            }
            let Ok(tree) = ws.view_tree(&window.copy, &|_| true, &|_, _| None) else {
                return;
            };
            let used = |node: &ViewNode| match self.used.get(&node.reference) {
                Some(names) if names.contains(&node.name) => None,
                names => Some(names.map_or(0, BTreeSet::len)),
            };
            let free = tree.nodes.into_iter().filter(|node| !node.disabled);
            let next = free
                .filter_map(|node| Some((used(&node)?, node)))
                .min_by_key(|(times, _)| *times);
            let Some((_, node)) = next else {
                return;
            };
            let (copy, at) = (&*window.copy, &*node.reference);
            if node.role == "textbox" {
                act(ws, copy, at, &ViewAct::Fill(TYPED.into()), TYPED);
                act(ws, copy, at, &ViewAct::Press("enter".into()), TYPED);
            } else {
                act(ws, copy, at, &ViewAct::Click, TYPED);
            }
            self.used
                .entry(node.reference)
                .or_default()
                .insert(node.name);
            // What it asks of the app is not done here: a player has no more.
            ws.take_outbox();
            ws.take_requests();
            self.problems(ws, Some(window));
            self.look(ws, window);
        }
    }

    /// Notes the parts that are new, and those that changed since they were.
    fn look(&mut self, ws: &Workspace, window: &Window) {
        for (key, state) in window.states(ws) {
            let Some(first) = self.first.get(&key) else {
                self.first.insert(key, state);
                continue;
            };
            if !same(first, &state) {
                self.edited.insert(key);
            }
        }
    }

    /// What keeps nothing is not in `before` either.
    fn kept(&mut self, ws: &Workspace, window: &Window, before: &mut BTreeMap<String, Data>) {
        for (key, part) in ws.kept_parts(&window.copy) {
            let source = part.source.as_deref();
            let location = || window.location(source, &key);
            if !part.saved {
                before.remove(&key);
            }
            if !part.saved && part.changes {
                self.report.tell(
                    "`saved = false` keeps nothing of what people change here",
                    location(),
                    Some("Remove `saved = false`"),
                );
            } else if part.forgets && window.owns(source) {
                self.report.tell(
                    "`init` ignores `previous`, so what people change here is lost when they \
                     close the app",
                    location(),
                    Some(
                        "Start it with `local state = previous or {}`, then fill in each missing \
                         field",
                    ),
                );
            }
        }
    }
}

/// Does `act` to `reference` of `copy` as the app's window would, where the
/// field holds `typed`.
fn act(ws: &mut Workspace, copy: &str, reference: &str, act: &ViewAct, typed: &str) {
    let Ok(acting) = ws.view_act(copy, &|_| true, reference, act) else {
        return;
    };
    match acting {
        Acting::Send { owner, action }
        | Acting::Copy {
            owner,
            then: Some(action),
            ..
        } => {
            ws.dispatch(&owner, &action);
        },
        Acting::Fill {
            owner,
            to,
            change: Some(msg),
            ..
        }
        | Acting::FieldKey {
            owner,
            to,
            msg: Some(msg),
            ..
        } => {
            let to = to.unwrap_or_else(|| owner.clone());
            ws.send(&owner, &to, Input::message(&msg, typed));
        },
        _ => {},
    }
}
