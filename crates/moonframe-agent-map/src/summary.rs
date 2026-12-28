//! What a map's side lists show at a moment, worked out here so that the
//! Luau that draws them walks a few rows and never the whole board.

use crate::{
    board::{Board, Group},
    time::{self, Stand},
};

/// The most rows of each list.
pub const MOST_WORKING: usize = 40;
pub const MOST_RECENT: usize = 25;
pub const MOST_CHILDREN: usize = 40;
pub const MOST_WITH: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub agent: usize,
    pub stand: Stand,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Total {
    pub key: String,
    pub seconds: i64,
    pub working: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// All that worked, and those a list has no room for among them.
    pub working_count: usize,
    pub working: Vec<Row>,
    pub recent: Vec<Row>,
    /// Those that worked most first.
    pub groups: Vec<Total>,
    pub seconds: i64,
}

/// Sums up the time from `from` to `at`. The lists are of the group `only`,
/// where given; the groups' totals are of all.
pub fn summary(board: &Board, group: Group, from: i64, at: i64, only: Option<&str>) -> Summary {
    let mut out = Summary::default();
    let mut totals: std::collections::BTreeMap<&str, (i64, usize)> = Default::default();
    let mut idle: Vec<Row> = Vec::new();
    for (index, agent) in board.agents.iter().enumerate() {
        let stand = time::stand(agent, at);
        if !stand.seen || !time::recent(agent, from) {
            continue;
        }
        let key = agent.key(group);
        let seconds = time::worked(agent, from, at);
        let total = totals.entry(key).or_default();
        total.0 += seconds;
        total.1 += usize::from(stand.working);
        out.seconds += seconds;
        if only.is_none_or(|only| only == key) {
            let row = Row {
                agent: index,
                stand,
            };
            if stand.working {
                out.working.push(row);
            } else {
                idle.push(row);
            }
        }
    }
    out.working_count = out.working.len();
    out.working = newest(out.working, MOST_WORKING);
    out.recent = newest(idle, MOST_RECENT);
    out.groups = totals
        .into_iter()
        .map(|(key, (seconds, working))| Total {
            key: key.to_owned(),
            seconds,
            working,
        })
        .collect();
    out.groups
        .sort_by(|a, b| b.seconds.cmp(&a.seconds).then(a.key.cmp(&b.key)));
    out
}

pub(crate) fn newest(mut rows: Vec<Row>, most: usize) -> Vec<Row> {
    let order = |row: &Row| (row.stand.since, row.agent);
    if rows.len() > most {
        rows.select_nth_unstable_by_key(most, order);
        rows.truncate(most);
    }
    rows.sort_unstable_by_key(order);
    rows
}

/// One session, up close.
#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub row: Row,
    pub seconds: i64,
    /// When it first worked, on the board.
    pub started: i64,
    pub parent: Option<Row>,
    /// Those at work first, and how many there are.
    pub children: Vec<Row>,
    pub children_count: usize,
    /// Those it wrote with, but for its parent and children, and how often.
    pub with: Vec<(Row, usize)>,
    pub messages: usize,
}

pub fn detail(board: &Board, one: usize, from: i64, at: i64) -> Detail {
    let row = |agent: usize| Row {
        agent,
        stand: time::stand(&board.agents[agent], at),
    };
    let mut children: Vec<Row> = board.children[one]
        .iter()
        .map(|&child| row(child))
        .filter(|row| row.stand.seen)
        .collect();
    children.sort_by_key(|row| (!row.stand.working, row.stand.since));
    let children_count = children.len();
    children.truncate(MOST_CHILDREN);
    let mut counts: std::collections::BTreeMap<usize, usize> = Default::default();
    let past = board.links.partition_point(|link| link.at <= at);
    for link in &board.links[..past] {
        if link.from == one {
            *counts.entry(link.to).or_default() += 1;
        } else if link.to == one {
            *counts.entry(link.from).or_default() += 1;
        }
    }
    let messages = counts.values().sum();
    let kin = |other: usize| board.parents[one] == Some(other) || board.parents[other] == Some(one);
    let mut with: Vec<(Row, usize)> = counts
        .into_iter()
        .filter(|(other, _)| !kin(*other))
        .map(|(other, count)| (row(other), count))
        .collect();
    with.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    with.truncate(MOST_WITH);
    let agent = &board.agents[one];
    Detail {
        row: row(one),
        seconds: time::worked(agent, from, at),
        started: agent.runs.first().map_or(at, |(start, _)| *start),
        parent: board.parents[one].map(row),
        children,
        children_count,
        with,
        messages,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn board() -> Board {
        Board::read(
            r#"{"from":0,"at":100000,"agents":[
              {"id":"lead","project":"A","runs":[[0,10],[60,-1]]},
              {"id":"one","project":"A","parent":"lead","runs":[[10,40]]},
              {"id":"two","project":"A","parent":"lead","runs":[[20,70]]},
              {"id":"far","project":"B","runs":[[30,35]]}],
             "links":[[0,1,10],[1,0,40],[0,3,33],[3,0,35]]}"#,
        )
        .unwrap()
    }

    #[test]
    fn a_moment_has_its_lists_and_totals() {
        let board = board();
        let now = summary(&board, Group::Project, 0, 65, None);
        let ids = |rows: &[Row]| rows.iter().map(|row| row.agent).collect::<Vec<_>>();
        assert_eq!(ids(&now.working), [0, 2]);
        assert_eq!(ids(&now.recent), [1, 3]);
        assert_eq!(
            (now.groups[0].key.as_str(), now.groups[0].seconds),
            ("A", 90)
        );
        assert_eq!((now.groups[0].working, now.seconds), (2, 95));
        let only = summary(&board, Group::Project, 0, 65, Some("B"));
        assert_eq!((only.working_count, only.groups.len()), (0, 2));
        assert_eq!(ids(&only.recent), [3]);
        let early = summary(&board, Group::Project, 0, 5, None);
        assert_eq!((early.working_count, early.recent.len()), (1, 0));
    }

    #[test]
    fn a_session_up_close_has_its_family_and_who_it_wrote_with() {
        let board = board();
        let lead = detail(&board, 0, 0, 65);
        let children: Vec<usize> = lead.children.iter().map(|row| row.agent).collect();
        assert_eq!(children, [2, 1]);
        assert_eq!((lead.messages, lead.with.len()), (4, 1));
        assert_eq!((lead.with[0].0.agent, lead.with[0].1), (3, 2));
        assert_eq!(detail(&board, 1, 0, 65).parent.unwrap().agent, 0);
    }
}
