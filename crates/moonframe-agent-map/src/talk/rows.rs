//! What of a [`Talk`] is listed, and which messages share a row.

use {
    super::{Access, Group, Kind, Role, Talk},
    std::collections::HashMap,
};

/// Things of one kind an agent does this soon after each other are one row: a
/// chat that runs a program twenty times says one thing, not twenty.
const SOON: i64 = 10 * 60 * 1000;

/// The kinds that show. All do, unless hidden.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    hidden: [bool; GROUPS.len()],
    /// Only what goes from one agent to another, or to a shared thing.
    pub between: bool,
}

/// The groups, as they are offered to be hidden.
pub const GROUPS: &[Group] = &[
    Group::Talk,
    Group::Control,
    Group::Chats,
    Group::Shared,
    Group::Own,
];

impl Shown {
    pub fn has(&self, group: Group) -> bool {
        place(group).is_none_or(|at| !self.hidden[at])
    }

    pub fn toggle(&mut self, group: Group) {
        if let Some(at) = place(group) {
            self.hidden[at] = !self.hidden[at];
        }
    }
}

fn place(group: Group) -> Option<usize> {
    GROUPS.iter().position(|one| *one == group)
}

/// One message, or several like it that were folded together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The indexes of [`Talk::lines`], in order. Never empty.
    pub lines: Vec<usize>,
}

impl Row {
    pub fn first(&self) -> usize {
        self.lines[0]
    }

    /// How many of them were said by `at`.
    pub fn said(&self, talk: &Talk, at: i64) -> usize {
        self.lines
            .partition_point(|line| talk.lines[*line].at <= at)
    }

    /// What it says at `at`, when that is not its one message's own words.
    pub fn folded(&self, talk: &Talk, at: i64) -> Option<String> {
        let count = self.said(talk, at);
        if count < 2 {
            return None;
        }
        Some(match talk.lines[self.first()].kind {
            Kind::Start => format!("Started {count} chats"),
            Kind::Shared(Access::Read) => format!("Looked {count} times"),
            Kind::Shared(Access::Changed) => format!("Changed it {count} times"),
            _ => format!("Woken {count} times by its own commands"),
        })
    }
}

/// The rows of a [`Talk`], in order of their first messages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub rows: Vec<Row>,
    /// How many messages each of [`GROUPS`] has, hidden or not.
    pub counts: Vec<usize>,
    /// How many are between agents only.
    pub between: usize,
}

impl Rows {
    pub fn new(talk: &Talk, shown: Shown) -> Self {
        let mut made = Self {
            counts: vec![0; GROUPS.len()],
            ..Self::default()
        };
        // The last row of each agent, and the kind and time it ends with.
        let mut last: HashMap<usize, (usize, Kind, usize, i64)> = HashMap::new();
        for (at, line) in talk.lines.iter().enumerate() {
            let you = |person: usize| talk.person(person).role == Role::You;
            let between = line.from != line.to && !you(line.from) && !you(line.to);
            let group = line.kind.group();
            // What is hidden by the one filter is not counted by the others.
            if between {
                made.between += 1;
            }
            if shown.between && !between {
                continue;
            }
            if let Some(place) = place(group) {
                made.counts[place] += 1;
            }
            if !shown.has(group) {
                continue;
            }
            // Started chats are each another; a thing looked at is the same.
            let to = if line.kind == Kind::Start {
                usize::MAX
            } else {
                line.to
            };
            if foldable(line.kind)
                && let Some((row, kind, with, until)) = last.get_mut(&line.from)
                && (*kind, *with) == (line.kind, to)
                && line.at - *until <= SOON
            {
                made.rows[*row].lines.push(at);
                *until = line.at;
                continue;
            }
            last.insert(line.from, (made.rows.len(), line.kind, to, line.at));
            made.rows.push(Row { lines: vec![at] });
        }
        made
    }

    /// When the row before the last of the first `said` began. Those that began
    /// at one time are said as one.
    pub fn before(&self, talk: &Talk, said: usize) -> Option<i64> {
        let begun = |row: &Row| talk.lines[row.first()].at;
        let last = begun(self.rows.get(said.checked_sub(1)?)?);
        let before = self.rows.partition_point(|row| begun(row) < last);
        Some(begun(&self.rows[before.checked_sub(1)?]))
    }

    /// How many rows have begun by `at`: the first so many.
    pub fn said(&self, talk: &Talk, at: i64) -> usize {
        self.rows
            .partition_point(|row| talk.lines[row.first()].at <= at)
    }
}

fn foldable(kind: Kind) -> bool {
    matches!(kind, Kind::Start | Kind::Shared(_) | Kind::Woken)
}
