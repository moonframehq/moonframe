//! The sessions a map shows, as a provider writes them: compact JSON, with
//! times in seconds from the board's start.

use {serde::Deserialize, std::collections::HashMap};

/// The most sessions and links one board takes.
pub const MOST_AGENTS: usize = 20_000;
pub const MOST_LINKS: usize = 200_000;

/// The end of a run that goes on.
pub const OPEN: i64 = -1;

/// What bubbles are gathered by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Group {
    App,
    Host,
    #[default]
    Project,
}

impl Group {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "app" => Self::App,
            "host" => Self::Host,
            "project" => Self::Project,
            _ => return None,
        })
    }
}

/// One agent session.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Agent {
    pub id: String,
    /// The id of the session that started it.
    pub parent: Option<String>,
    pub title: String,
    pub project: String,
    /// The agent's name: Claude Code, Codex.
    pub app: String,
    /// The computer it runs on.
    pub host: String,
    /// When it worked, in order: seconds from the board's start, the end
    /// [`OPEN`] while it does.
    pub runs: Vec<(i64, i64)>,
}

impl Agent {
    pub fn key(&self, group: Group) -> &str {
        match group {
            Group::App => &self.app,
            Group::Host => &self.host,
            Group::Project => &self.project,
        }
    }
}

#[derive(Deserialize)]
struct Written {
    from: i64,
    at: i64,
    #[serde(default)]
    agents: Vec<Agent>,
    #[serde(default)]
    links: Vec<(u32, u32, i64)>,
}

/// One message: the sessions it went from and to, by index, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    pub at: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    /// When it starts, in milliseconds since 1970, and how many seconds later
    /// it was written.
    pub from: i64,
    pub end: i64,
    pub agents: Vec<Agent>,
    /// The index of the session that started each.
    pub parents: Vec<Option<usize>>,
    pub children: Vec<Vec<usize>>,
    /// In order of time.
    pub links: Vec<Link>,
}

impl Board {
    pub fn read(text: &str) -> Result<Self, String> {
        let written: Written = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if written.agents.len() > MOST_AGENTS || written.links.len() > MOST_LINKS {
            return Err(format!(
                "a map takes {MOST_AGENTS} sessions and {MOST_LINKS} links at most"
            ));
        }
        let end = written
            .at
            .checked_sub(written.from)
            .filter(|span| *span > 0)
            .ok_or("`at` comes after `from`")?
            / 1000;
        let agents = written.agents;
        let index: HashMap<&str, usize> = agents
            .iter()
            .enumerate()
            .map(|(at, agent)| (agent.id.as_str(), at))
            .collect();
        if index.len() != agents.len() {
            return Err("two sessions have the same `id`".to_owned());
        }
        let parents: Vec<Option<usize>> = agents
            .iter()
            .enumerate()
            .map(|(at, agent)| {
                let parent = index.get(agent.parent.as_deref()?).copied();
                parent.filter(|parent| *parent != at)
            })
            .collect();
        let mut children = vec![Vec::new(); agents.len()];
        for (at, parent) in parents.iter().enumerate() {
            if let Some(parent) = parent {
                children[*parent].push(at);
            }
        }
        let mut links: Vec<Link> = written
            .links
            .into_iter()
            .map(|(from, to, at)| Link {
                from: from as usize,
                to: to as usize,
                at,
            })
            .filter(|link| {
                link.from != link.to && link.from < agents.len() && link.to < agents.len()
            })
            .collect();
        links.sort_by_key(|link| link.at);
        Ok(Self {
            from: written.from,
            end,
            agents,
            parents,
            children,
            links,
        })
    }

    /// The session `at`, those it comes from, and all that came of it.
    pub fn family(&self, at: usize) -> Vec<bool> {
        let mut family = vec![false; self.agents.len()];
        let mut up = Some(at);
        while let Some(one) = up.filter(|one| !family[*one]) {
            family[one] = true;
            up = self.parents[one];
        }
        let mut down = self.children[at].clone();
        while let Some(one) = down.pop() {
            if !std::mem::replace(&mut family[one], true) {
                down.extend(&self.children[one]);
            }
        }
        family
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_board_finds_parents_and_drops_links_to_nothing() {
        let board = Board::read(
            r#"{"from":0,"at":10000,"agents":[
                {"id":"a","runs":[[0,5]]},{"id":"b","parent":"a"},{"id":"c","parent":"b"},
                {"id":"d","parent":"gone"},{"id":"e","parent":"e"}],
               "links":[[1,0,7],[0,1,2],[0,9,3],[2,2,1]]}"#,
        )
        .unwrap();
        assert_eq!(board.end, 10);
        assert_eq!(board.parents, [None, Some(0), Some(1), None, None]);
        let times: Vec<i64> = board.links.iter().map(|link| link.at).collect();
        assert_eq!(times, [2, 7]);
        assert_eq!(board.family(1), [true, true, true, false, false]);
    }

    #[test]
    fn parents_in_a_ring_end() {
        let board = Board::read(
            r#"{"from":0,"at":1000,"agents":[{"id":"a","parent":"b"},{"id":"b","parent":"a"}]}"#,
        )
        .unwrap();
        assert_eq!(board.family(0), [true, true]);
    }

    #[test]
    fn what_is_not_a_board_says_why() {
        assert!(Board::read("{").is_err());
        assert!(Board::read(r#"{"from":5,"at":5}"#).is_err());
        let twice = r#"{"from":0,"at":1000,"agents":[{"id":"a"},{"id":"a"}]}"#;
        assert!(Board::read(twice).unwrap_err().contains("same"));
    }
}
