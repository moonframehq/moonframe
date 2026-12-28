//! One chat as a sequence: a column for each that takes part, and a step down
//! for each row.

use {
    super::{Role, Rows, Talk},
    std::collections::HashMap,
};

/// The most columns; who says less shares the last.
const COLUMNS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Column {
    /// By its index in [`Talk::people`].
    One(usize),
    /// So many who say little.
    Others(usize),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sequence {
    /// The chat's index in [`Talk::people`].
    pub chat: usize,
    pub columns: Vec<Column>,
    /// The rows it is in, by their index, in order.
    pub steps: Vec<usize>,
    /// The column of each person who has one.
    places: HashMap<usize, usize>,
}

impl Sequence {
    /// All of `chat` in `rows`: what it and its sub-agents say and hear.
    pub fn new(talk: &Talk, rows: &Rows, chat: usize) -> Self {
        let own = |person: usize| talk.person(person).chat == chat;
        let mut said: HashMap<usize, usize> = HashMap::new();
        // In the order they come in, so that the columns do not depend on a
        // map's.
        let mut people = Vec::new();
        let mut steps = Vec::new();
        for (at, row) in rows.rows.iter().enumerate() {
            let line = &talk.lines[row.first()];
            if !own(line.from) && !own(line.to) {
                continue;
            }
            steps.push(at);
            for person in [line.from, line.to] {
                let count = said.entry(person).or_insert_with(|| {
                    people.push(person);
                    0
                });
                *count += 1;
            }
        }
        // The user, the chat, and then who says most.
        let rank = |person: usize| match talk.person(person).role {
            Role::You => 0,
            _ if person == chat => 1,
            _ => 2,
        };
        people.sort_by_key(|person| (rank(*person), std::cmp::Reverse(said[person])));
        let alone = if people.len() > COLUMNS {
            COLUMNS - 1
        } else {
            people.len()
        };
        let mut columns: Vec<Column> = people[..alone].iter().copied().map(Column::One).collect();
        if people.len() > alone {
            columns.push(Column::Others(people.len() - alone));
        }
        let places = people
            .iter()
            .enumerate()
            .map(|(at, person)| (*person, at.min(alone)))
            .collect();
        Self {
            chat,
            columns,
            steps,
            places,
        }
    }

    /// The columns a row goes from and to; the same for what an agent does by
    /// itself, and between two who share the last.
    pub fn ends(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        Some((*self.places.get(&from)?, *self.places.get(&to)?))
    }
}
