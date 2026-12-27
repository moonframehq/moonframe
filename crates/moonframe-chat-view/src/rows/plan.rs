//! Which rows a transcript has, before any is built: one entry each, or a
//! run of tool calls with the thoughts between them. Reads what the entries
//! are, not their text, so it stays cheap over a long chat.

use {
    crate::suggest,
    herdr_chat_protocol::{Entry, EntryId, EntryKind, Tool},
    std::{
        collections::{HashMap, HashSet},
        ops::Range,
    },
};

/// Sub-agents' steps, oldest first, by the call they are steps of.
pub(super) type Steps<'a> = HashMap<&'a str, Vec<&'a Tool>>;

/// One row to be.
pub(super) enum Piece<'a> {
    Entry {
        entry: &'a Entry,
        streaming: bool,
    },
    /// A run that called a tool, by where its entries are; steps lie
    /// between them (see [`Plan::run`]).
    Group {
        entries: Range<usize>,
        live: bool,
    },
}

pub(super) struct Plan<'a> {
    entries: &'a [Entry],
    /// Every row, oldest first.
    pub pieces: Vec<Piece<'a>>,
    pub steps: Steps<'a>,
}

impl<'a> Plan<'a> {
    pub fn new(entries: &'a [Entry], working: bool) -> Self {
        let mut plan = Self {
            entries,
            pieces: Vec::new(),
            steps: steps(entries),
        };
        let last = plan.entries.len().saturating_sub(1);
        let mut run = 0;
        for (index, entry) in plan.entries.iter().enumerate() {
            let streaming = working && index == last;
            match &entry.kind {
                EntryKind::Tool(_) | EntryKind::Thought { .. } => continue,
                // An answer may hold nothing but suggestions: no row, but it
                // ends the run all the same.
                EntryKind::Agent { text } if !suggest::speaks(text, streaming) => {
                    plan.end(run..index, false);
                },
                _ => {
                    plan.end(run..index, false);
                    plan.pieces.push(Piece::Entry { entry, streaming });
                },
            }
            run = index + 1;
        }
        plan.end(run..plan.entries.len(), working);
        plan
    }

    /// The entries of a run, without the steps, which count in their call.
    pub fn run(&self, range: &Range<usize>) -> impl Iterator<Item = &'a Entry> {
        let entries = self.entries.get(range.clone()).unwrap_or_default();
        entries.iter().filter(|entry| !self.is_step(entry))
    }

    /// The entry the row of `piece` is named after, its first.
    pub fn first(&self, piece: &Piece) -> Option<EntryId> {
        match piece {
            Piece::Entry { entry, .. } => Some(entry.id),
            Piece::Group { entries, .. } => self.run(entries).next().map(|entry| entry.id),
        }
    }

    fn is_step(&self, entry: &Entry) -> bool {
        // Most chats have no sub-agent.
        if self.steps.is_empty() {
            return false;
        }
        let EntryKind::Tool(tool) = &entry.kind else {
            return false;
        };
        tool.parent
            .as_deref()
            .is_some_and(|parent| self.steps.contains_key(parent))
    }

    /// Ends a run of thoughts and tool calls: one group when it called any
    /// tool, else each thought as a row of its own.
    fn end(&mut self, range: Range<usize>, live: bool) {
        if range.is_empty() {
            return;
        }
        let called = self
            .run(&range)
            .any(|entry| matches!(entry.kind, EntryKind::Tool(_)));
        if called {
            self.pieces.push(Piece::Group {
                entries: range,
                live,
            });
            return;
        }
        let thoughts = self.pieces.len();
        let run = self.run(&range).map(|entry| Piece::Entry {
            entry,
            streaming: false,
        });
        let run: Vec<Piece> = run.collect();
        self.pieces.extend(run);
        if let Some(Piece::Entry { streaming, .. }) = self.pieces[thoughts..].last_mut() {
            *streaming = live;
        }
    }
}

/// The steps of the calls `entries` has; a step whose call is not there is
/// a call like any other.
fn steps(entries: &[Entry]) -> Steps<'_> {
    let tools = || {
        entries.iter().filter_map(|entry| match &entry.kind {
            EntryKind::Tool(tool) => Some(tool),
            _ => None,
        })
    };
    let mut steps = Steps::new();
    for tool in tools() {
        if let Some(parent) = tool.parent.as_deref() {
            steps.entry(parent).or_default().push(tool);
        }
    }
    if steps.is_empty() {
        return steps;
    }
    let present: HashSet<&str> = tools()
        .map(|tool| tool.call_id.as_str())
        .filter(|call| steps.contains_key(call))
        .collect();
    steps.retain(|parent, _| present.contains(parent));
    steps
}
