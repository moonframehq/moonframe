//! What the logs say, as the map takes it.

use {
    crate::{
        logs::{App, Log, Logs},
        peers::Peers,
        project,
        turns::OPEN,
    },
    serde::Serialize,
    std::collections::{HashMap, HashSet},
};

const DAY: i64 = 86_400_000;
/// An agent that starts in a new worktree this soon after it was made was
/// started by the one that made it.
const SOON: i64 = 15 * 60_000;
/// A log's clock and a file's may be this far apart.
const EARLY: i64 = 60_000;

pub(crate) struct Board {
    pub(crate) text: String,
    pub(crate) sessions: usize,
    pub(crate) working: bool,
    /// How many computers they ran on.
    pub(crate) hosts: usize,
}

#[derive(Serialize)]
struct Written {
    from: i64,
    at: i64,
    agents: Vec<Agent>,
    links: Vec<(usize, usize, i64)>,
}

#[derive(Serialize)]
struct Agent {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    title: String,
    project: String,
    app: String,
    host: String,
    runs: Vec<(i64, i64)>,
}

/// This computer, as the user calls it. Sessions of others have theirs.
pub(crate) const HERE: &str = if cfg!(target_os = "macos") {
    "This Mac"
} else {
    "This computer"
};

/// `claude:<session>`.
fn id(app: App, session: &str) -> String {
    format!("{}:{session}", app.id())
}

pub(crate) fn write(logs: &Logs, peers: &Peers, now: i64, days: i64) -> Board {
    let from = now - days * DAY;
    let mut shown: Vec<(&Log, Vec<(i64, i64)>)> = logs
        .iter()
        .filter_map(|log| {
            let mut runs = log.session.turns.runs(now);
            runs.retain(|(_, end)| *end == OPEN || *end >= from);
            (!runs.is_empty() && !log.session.id.is_empty()).then_some((log, runs))
        })
        .collect();
    // The same order each time, whatever the files' is.
    shown.sort_by(|(a, x), (b, y)| (x[0].0, &a.session.id).cmp(&(y[0].0, &b.session.id)));
    // Two logs may be of one session: the first stays.
    let mut index: HashMap<String, usize> = HashMap::new();
    shown.retain(|(log, _)| {
        let next = index.len();
        let mut new = false;
        index
            .entry(id(log.app, &log.session.id))
            .or_insert_with(|| {
                new = true;
                next
            });
        new
    });

    let mut parents: Vec<Option<usize>> = shown
        .iter()
        .map(|(log, _)| {
            let parent = log.session.parent.as_ref()?;
            index.get(&id(log.app, parent)).copied()
        })
        .collect();
    let mut by_folder: HashMap<&str, Vec<usize>> = HashMap::new();
    for (at, (log, _)) in shown.iter().enumerate() {
        by_folder.entry(&log.session.cwd).or_default().push(at);
    }
    for (maker, (log, _)) in shown.iter().enumerate() {
        for (at, folder) in &log.session.spawned {
            // In order of time, so the first of them is the one.
            let child = by_folder
                .get(folder.as_str())
                .into_iter()
                .flatten()
                .copied()
                .find(|child| {
                    let first = shown[*child].0.session.turns.first().unwrap_or(0);
                    *child != maker && first >= at - EARLY && first <= at + SOON
                });
            if let Some(child) = child
                && parents[child].is_none()
                && parents[maker] != Some(child)
            {
                parents[child] = Some(maker);
            }
        }
    }

    let since = |at: i64| (at - from).max(0) / 1000;
    let told = |&(start, end): &(i64, i64)| {
        let end = if end == OPEN {
            OPEN
        } else {
            since(end)
        };
        (since(start), end)
    };
    let mut links = Vec::new();
    for (at, (log, runs)) in shown.iter().enumerate() {
        if let Some(parent) = parents[at] {
            links.push((parent, at, since(runs[0].0)));
            if let Some((_, end)) = runs.last().filter(|(_, end)| *end != OPEN) {
                links.push((at, parent, since(*end)));
            }
        }
        for after in &log.session.after {
            if let Some(&before) = index.get(&id(log.app, after)).filter(|one| **one != at) {
                links.push((before, at, since(runs[0].0)));
            }
        }
    }

    let mut projects: HashMap<&str, String> = HashMap::new();
    let mut working = false;
    let mut agents: Vec<Agent> = shown
        .iter()
        .enumerate()
        .map(|(at, (log, runs))| {
            let session = &log.session;
            let name = projects
                .entry(&session.cwd)
                .or_insert_with(|| project::project(&session.cwd, &logs.home));
            let title = session.named.as_ref().or(session.typed.as_ref());
            working |= runs.last().is_some_and(|(_, end)| *end == OPEN);
            Agent {
                id: name_of(log),
                parent: parents[at].map(|parent| name_of(shown[parent].0)),
                title: title.cloned().unwrap_or_else(|| "Untitled".to_owned()),
                project: name.clone(),
                app: log.app.name().to_owned(),
                host: HERE.to_owned(),
                runs: runs.iter().map(told).collect(),
            }
        })
        .collect();
    for (peer, mut runs) in peers.iter(now) {
        runs.retain(|(_, end)| *end == OPEN || *end >= from);
        if runs.is_empty() {
            continue;
        }
        working |= runs.last().is_some_and(|(_, end)| *end == OPEN);
        agents.push(Agent {
            id: peer.id.clone(),
            parent: None,
            title: peer.title.clone().unwrap_or_else(|| "Untitled".to_owned()),
            project: project::elsewhere(&peer.cwd),
            app: peer.app.clone(),
            host: peer.host.clone(),
            runs: runs.iter().map(told).collect(),
        });
    }
    let hosts: HashSet<&str> = agents.iter().map(|agent| agent.host.as_str()).collect();
    let hosts = hosts.len();
    let written = Written {
        from,
        at: now,
        agents,
        links,
    };
    Board {
        sessions: written.agents.len(),
        text: serde_json::to_string(&written).unwrap_or_default(),
        working,
        hosts,
    }
}

/// Its id on the map: `past:claude:<session>` for one the `past` provider can
/// carry on: neither a helper's nor a script's, nor a chat of an app on
/// Moonframe, and with a folder and something the user typed or named.
fn name_of(log: &Log) -> String {
    let id = id(log.app, &log.session.id);
    let session = &log.session;
    let blank = session.cwd.is_empty() || (session.named.is_none() && session.typed.is_none());
    if session.closed || blank || project::own(&session.cwd) {
        id
    } else {
        format!("past:{id}")
    }
}
