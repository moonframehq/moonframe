//! Progress is private to one chat. Use a separate id space and schema so
//! diagram grants, edits, copies and undo cannot ever mutate its evidence.
use {
    crate::{author::Author, board::is_id, mcp::fresh},
    moonframe_providers::mcp::caller::Caller,
    serde::{Deserialize, Serialize},
    std::{
        collections::HashSet,
        time::{SystemTime, UNIX_EPOCH},
    },
};

pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs())
}

#[derive(Serialize, Deserialize)]
pub(super) struct Board {
    pub id: String,
    title: String,
    pub jobs: Vec<Job>,
    revision: u64,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Job {
    pub id: String,
    pub title: String,
    line: String,
    at: u64,
    pub owner: Option<String>,
    steps: Vec<Step>,
}
#[derive(Serialize, Deserialize)]
struct Step {
    id: String,
    text: String,
    state: State,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum State {
    Checked,
    Next,
    Now,
    Said,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Open {
    title: String,
    jobs: Vec<Plan>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    id: String,
    title: String,
    steps: Vec<Add>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    id: String,
    text: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Report {
    board: String,
    pub job: String,
    step: Option<String>,
    state: Option<State>,
    line: Option<String>,
    #[serde(default)]
    add_steps: Vec<Add>,
    question: Option<String>,
    choices: Option<Vec<String>>,
}

fn valid(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.contains(char::is_control)
}

impl Job {
    fn add(&mut self, steps: Vec<Add>) -> Result<(), String> {
        if !(1..=24).contains(&(self.steps.len() + steps.len())) {
            return Err("give 1 to 24 steps per job".into());
        }
        for Add { id, text } in steps {
            if !is_id(&id) || self.steps.iter().any(|s| s.id == id) || !valid(&text, 160) {
                return Err("give each step a unique short id and text up to 160 bytes".into());
            }
            self.steps.push(Step {
                id,
                text,
                state: State::Next,
            });
        }
        Ok(())
    }
}

impl Board {
    pub fn open(author: &Author, open: Open) -> Result<Self, String> {
        if matches!(author.role, Some(Caller::Helper(_))) {
            return Err("only the chat starts a board".into());
        }
        if !(1..=12).contains(&open.jobs.len()) || !valid(&open.title, 80) {
            return Err("give a short title and 1 to 12 jobs".into());
        }
        let mut ids = HashSet::new();
        let mut jobs = Vec::new();
        for Plan { id, title, steps } in open.jobs {
            if !is_id(&id) || !ids.insert(id.clone()) || !valid(&title, 80) {
                return Err("give each job a unique short id and title up to 80 bytes".into());
            }
            let mut job = Job {
                id,
                title,
                line: String::new(),
                at: now(),
                owner: None,
                steps: Vec::new(),
            };
            job.add(steps)?;
            jobs.push(job);
        }
        Ok(Self {
            id: format!("progress:{}", fresh()),
            title: open.title,
            jobs,
            revision: 0,
        })
    }

    pub fn unfinished(&self) -> bool {
        self.jobs.iter().any(|j| {
            j.steps
                .iter()
                .any(|s| matches!(s.state, State::Next | State::Now))
        })
    }

    // This is a private draft. Only a successful report is committed.
    pub fn report(&mut self, author: &Author, r: Report) -> Result<(), String> {
        if r.board != self.id {
            return Err("this is not the current progress board".into());
        }
        let job = self
            .jobs
            .iter_mut()
            .find(|j| j.id == r.job)
            .ok_or("no such job")?;
        let checking = r.state == Some(State::Checked);
        if checking {
            if author.role != Some(Caller::Chat)
                || r.line.is_some()
                || !r.add_steps.is_empty()
                || r.question.is_some()
            {
                return Err("only an identified main agent can check a step, on its own".into());
            }
        } else {
            match &author.role {
                Some(Caller::Helper(id)) if job.owner.is_none() => job.owner = Some(id.clone()),
                Some(Caller::Helper(id)) if job.owner.as_ref() == Some(id) => {},
                _ if job.owner.is_some() => return Err("another helper owns this job".into()),
                _ => {},
            }
        }
        if r.line.is_none() && r.state.is_none() && r.add_steps.is_empty() && r.question.is_none() {
            return Err("give a change".into());
        }
        if let Some(line) = r.line {
            if !valid(&line, 240) {
                return Err("give a line up to 240 bytes".into());
            }
            job.line = line;
        }
        job.add(r.add_steps)?;
        match (r.step, r.state) {
            (None, None) => {},
            (Some(id), Some(state)) if state != State::Next => {
                let old = job
                    .steps
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or("no such step")?
                    .state;
                if checking && !matches!(old, State::Said | State::Checked) {
                    return Err("check only after the helper reports said".into());
                }
                if old == State::Checked && !checking || old == State::Said && state == State::Now {
                    return Err("cannot regress a completed step".into());
                }
                for step in &mut job.steps {
                    if step.id == id {
                        step.state = state
                    } else if state == State::Now && step.state == State::Now {
                        step.state = State::Next
                    }
                }
            },
            _ => return Err("give step and state together: now, said or checked".into()),
        }
        if !checking {
            job.at = now()
        }
        self.revision += 1;
        Ok(())
    }
}

impl Report {
    pub fn question(&self) -> Result<Option<(&str, &[String])>, String> {
        match (&self.question, &self.choices) {
            (None, None) => Ok(None),
            (Some(q), Some(c))
                if valid(q, 400)
                    && (2..=4).contains(&c.len())
                    && c.iter().all(|s| valid(s, 60))
                    && c.iter().collect::<HashSet<_>>().len() == c.len() =>
            {
                Ok(Some((q, c)))
            },
            _ => Err("give a short question and 2 to 4 distinct choices".into()),
        }
    }
}
