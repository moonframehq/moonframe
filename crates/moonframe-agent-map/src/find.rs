//! Which sessions a search finds: by title and project here, and by what was
//! said in them where the owner looked that up and gives their ids.

use {
    crate::{
        board::{Agent, Board},
        summary::{Row, newest},
        time,
    },
    std::collections::HashSet,
};

/// The most rows of each list.
pub const MOST_FOUND: usize = 100;

/// How a session was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Each word is in its title or project.
    Titled,
    /// The owner named it.
    Said,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Find {
    words: Vec<String>,
    said: HashSet<String>,
    /// One for each session of the board it last looked through.
    hits: Vec<Option<Hit>>,
}

/// What a search found by a moment, newest first, and how many there are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub titled: Vec<Row>,
    pub titled_count: usize,
    pub said: Vec<Row>,
    pub said_count: usize,
    /// The sessions counted that have no place in either list.
    pub unlisted: Vec<usize>,
}

impl Find {
    /// A search for `words` and the sessions with the ids `said`; none without
    /// a word.
    pub fn new(words: &str, said: impl IntoIterator<Item = String>) -> Option<Self> {
        let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
        (!words.is_empty()).then(|| Self {
            words,
            said: said.into_iter().collect(),
            hits: Vec::new(),
        })
    }

    pub fn look(&mut self, board: &Board) {
        self.hits = board.agents.iter().map(|agent| self.hit(agent)).collect();
    }

    fn hit(&self, agent: &Agent) -> Option<Hit> {
        let (title, project) = (agent.title.to_lowercase(), agent.project.to_lowercase());
        let has = |word: &String| title.contains(word) || project.contains(word);
        if self.words.iter().all(has) {
            return Some(Hit::Titled);
        }
        self.said.contains(&agent.id).then_some(Hit::Said)
    }

    pub fn finds(&self, agent: usize) -> bool {
        self.hits.get(agent).is_some_and(Option::is_some)
    }

    /// Those of `board` it finds that worked since `from` and were there `at`,
    /// of the ones `wanted`.
    pub fn found(
        &self,
        board: &Board,
        from: i64,
        at: i64,
        wanted: impl Fn(&Agent) -> bool,
    ) -> Found {
        let (mut titled, mut said) = (Vec::new(), Vec::new());
        for (index, (agent, hit)) in board.agents.iter().zip(&self.hits).enumerate() {
            let Some(hit) = hit else {
                continue;
            };
            let stand = time::stand(agent, at);
            if !stand.seen || !time::recent(agent, from) || !wanted(agent) {
                continue;
            }
            let row = Row {
                agent: index,
                stand,
            };
            match hit {
                Hit::Titled => titled.push(row),
                Hit::Said => said.push(row),
            }
        }
        let mut unlisted = Vec::new();
        Found {
            titled_count: titled.len(),
            said_count: said.len(),
            titled: listed(titled, &mut unlisted),
            said: listed(said, &mut unlisted),
            unlisted,
        }
    }
}

/// The newest of `rows`, and which were left out.
fn listed(rows: Vec<Row>, unlisted: &mut Vec<usize>) -> Vec<Row> {
    if rows.len() <= MOST_FOUND {
        return newest(rows, MOST_FOUND);
    }
    let all: Vec<usize> = rows.iter().map(|row| row.agent).collect();
    let rows = newest(rows, MOST_FOUND);
    let kept: HashSet<usize> = rows.iter().map(|row| row.agent).collect();
    unlisted.extend(all.into_iter().filter(|agent| !kept.contains(agent)));
    rows
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn board() -> Board {
        Board::read(
            r#"{"from":0,"at":100000,"agents":[
              {"id":"a","title":"Draw the Elevation","project":"trails","runs":[[60,-1]]},
              {"id":"b","title":"Read elevation","project":"thesis","runs":[[10,40]]},
              {"id":"c","title":"Try another way","project":"trails","runs":[[20,70]]},
              {"id":"d","title":"Tidy","project":"trails","runs":[[30,35]]}]}"#,
        )
        .unwrap()
    }

    fn find(words: &str, said: &[&str]) -> Option<Find> {
        let mut find = Find::new(words, said.iter().map(|id| (*id).to_owned()))?;
        find.look(&board());
        Some(find)
    }

    fn ids(rows: &[Row]) -> Vec<usize> {
        rows.iter().map(|row| row.agent).collect()
    }

    #[test]
    fn titles_and_projects_come_apart_from_what_was_said() {
        let search = find("ELEVATION", &["c", "a", "gone"]).unwrap();
        let found = search.found(&board(), 0, 90, |_| true);
        assert_eq!(
            (ids(&found.titled), ids(&found.said)),
            (vec![0, 1], vec![2])
        );
        assert_eq!((found.titled_count, found.said_count), (2, 1));
        assert!(search.finds(2) && !search.finds(3));
        // Each word somewhere, the title and the project together.
        let both = find("trails draw", &[]).unwrap();
        assert_eq!(ids(&both.found(&board(), 0, 90, |_| true).titled), [0]);
        assert!(find("  ", &["c"]).is_none());
    }

    #[test]
    fn it_tells_which_have_no_place_in_the_lists() {
        // The last one there is the one that worked longest ago.
        let agents: Vec<String> = (0..=MOST_FOUND)
            .map(|index| {
                let end = 1000 - index;
                format!(r#"{{"id":"{index}","title":"Same","project":"p","runs":[[0,{end}]]}}"#)
            })
            .collect();
        let board = format!(
            r#"{{"from":0,"at":2000000,"agents":[{}]}}"#,
            agents.join(",")
        );
        let board = Board::read(&board).unwrap();
        let mut search = Find::new("same", []).unwrap();
        search.look(&board);
        let found = search.found(&board, 0, 2000, |_| true);
        assert_eq!(found.titled.len(), MOST_FOUND);
        assert_eq!(found.titled_count, MOST_FOUND + 1);
        assert_eq!(found.unlisted, [MOST_FOUND]);
        // One too old for the map is not counted, so it is not told either.
        let found = search.found(&board, 1000 - MOST_FOUND as i64 + 1, 2000, |_| true);
        assert_eq!((found.titled_count, found.unlisted), (MOST_FOUND, vec![]));
    }

    #[test]
    fn it_finds_only_what_the_map_shows_by_then() {
        let search = find("elevation", &["c"]).unwrap();
        let early = search.found(&board(), 0, 15, |_| true);
        assert_eq!((ids(&early.titled), early.said_count), (vec![1], 0));
        let late = search.found(&board(), 50, 90, |_| true);
        assert_eq!((ids(&late.titled), ids(&late.said)), (vec![0], vec![2]));
        let one = search.found(&board(), 0, 90, |agent| agent.project == "thesis");
        assert_eq!((ids(&one.titled), one.said_count), (vec![1], 0));
    }
}
