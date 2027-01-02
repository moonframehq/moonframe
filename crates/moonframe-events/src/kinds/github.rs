//! GitHub Actions: the `workflow_run` webhook, and the list of runs GitHub
//! keeps for months. Both describe a run alike.

use {
    crate::{
        event::{Event, Heard, State},
        source::{Ask, Pulled, Since, short, text},
        time,
    },
    serde_json::Value,
};

/// How long a failure on a branch nobody pushes to again is held against it.
const BRANCH_FOR: u64 = 24 * 3600;
/// The most pages of a repository's runs read at once: 1,800 runs signed in.
/// Signed out GitHub answers 60 times an hour: all repositories share a few.
fn pages(since: &Since<'_>) -> usize {
    if since.signed {
        60
    } else {
        (10 / since.source.repos.len().max(1)).max(1)
    }
}

fn took(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, seconds) => format!("{seconds}s"),
        (0, minutes, seconds) => format!("{minutes}m {seconds:02}s"),
        (hours, minutes, _) => format!("{hours}h {minutes:02}m"),
    }
}

pub fn id(run: &Value) -> String {
    format!(
        "gh:{}:{}",
        run["id"],
        run["run_attempt"].as_u64().unwrap_or(1)
    )
}

/// A run's event, or `None` for one that says nothing: skipped or cancelled.
fn event(run: &Value, repository: &Value) -> Option<Event> {
    let started = time::parse(text(run, "run_started_at"))
        .or_else(|| time::parse(text(run, "created_at")))?;
    let updated = time::parse(text(run, "updated_at")).unwrap_or(started);
    let length = took(updated.saturating_sub(started));
    let (state, how) = match (text(run, "status"), text(run, "conclusion")) {
        ("completed", "success") => (State::Ok, format!("passed in {length}")),
        ("completed", "failure") => (State::Fail, format!("failed in {length}")),
        ("completed", "timed_out") => (State::Fail, format!("ran out of time after {length}")),
        ("completed", "startup_failure") => (State::Fail, "could not start".to_owned()),
        ("completed", "action_required") => (State::Info, "waits for an approval".to_owned()),
        ("completed", _) => return None,
        _ => (State::Run, "started".to_owned()),
    };
    let (full, branch) = (text(repository, "full_name"), text(run, "head_branch"));
    let name = full.rsplit('/').next().unwrap_or(full);
    // Some workflows put the commit in their name: that is no other workflow.
    let workflow = text(run, "name")
        .split(" @ ")
        .next()
        .unwrap_or("")
        .to_owned();
    // A run of a branch lists every pull request that has it, whoever's.
    let of_pull = text(run, "event").starts_with("pull_request");
    let pull = run["pull_requests"][0]["number"]
        .as_u64()
        .filter(|_| of_pull);
    let at = if state == State::Run {
        started
    } else {
        updated
    };
    let mut event = Event::new(
        id(run),
        at,
        state,
        format!("{full}/{}/{}", run["workflow_id"], short(branch, 120)),
    );
    event.seen = updated;
    event.title = pull.map_or_else(
        || format!("{name} {}", short(branch, 40)),
        |number| format!("{name} #{number}"),
    );
    let about = short(text(run, "display_title"), 100);
    event.text = if about.is_empty() || about == text(run, "name") {
        format!("{workflow} {how}")
    } else {
        format!("{workflow} {how} · {about}")
    };
    event.url = Some(text(run, "html_url").to_owned());
    let main = match text(repository, "default_branch") {
        "" => matches!(branch, "main" | "master"),
        main => branch == main,
    };
    event.until = (!main).then_some(at + BRANCH_FOR);
    Some(event)
}

pub fn hook(name: &str, body: &Value) -> Vec<Event> {
    if name != "workflow_run" {
        return Vec::new();
    }
    event(&body["workflow_run"], &body["repository"])
        .into_iter()
        .collect()
}

/// The run a skipped or cancelled one was said to have started as.
pub fn undone(body: &Value) -> Option<String> {
    let run = &body["workflow_run"];
    let over = text(run, "status") == "completed";
    (over && event(run, &body["repository"]).is_none()).then(|| id(run))
}

/// Steps are `list/<repository>/<page>` and then `run/<place in chase>`.
pub fn ask(since: &Since<'_>) -> Option<Ask> {
    list(since, 0, 1)
}

fn per_page(since: &Since<'_>) -> usize {
    // A run is some 13 KB, and the account's answers are held to 1 MB.
    if !since.signed && since.now.saturating_sub(since.from) > 3600 {
        100
    } else {
        30
    }
}

fn list(since: &Since<'_>, at: usize, page: usize) -> Option<Ask> {
    let Some(repo) = since.source.repos.get(at) else {
        return chase(since, 0);
    };
    Some(Ask {
        step: format!("list/{at}/{page}"),
        url: format!(
            "https://api.github.com/repos/{repo}/actions/runs?per_page={}&page={page}",
            per_page(since)
        ),
        signed: true,
    })
}

fn chase(since: &Since<'_>, at: usize) -> Option<Ask> {
    Some(Ask {
        step: format!("run/{at}"),
        url: since.chase.get(at)?.clone(),
        signed: true,
    })
}

/// Where a run is asked after: its page's address on the API.
pub fn address(event: &Event) -> Option<String> {
    let path = event.url.as_ref()?.strip_prefix("https://github.com/")?;
    let mut parts = path.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    let run = event.id.split(':').nth(1)?;
    Some(format!(
        "https://api.github.com/repos/{owner}/{name}/actions/runs/{run}"
    ))
}

fn into(out: &mut Pulled, run: &Value) {
    match event(run, &run["repository"]) {
        Some(mut event) => {
            event.heard = Heard::Pull;
            out.events.push(event);
        },
        None => out.gone.push(id(run)),
    }
}

pub fn pulled(since: &Since<'_>, step: &str, body: &Value) -> Result<Pulled, String> {
    let mut parts = step.split('/');
    let what = parts.next().unwrap_or("");
    let mut number = || {
        parts
            .next()
            .and_then(|part| part.parse::<usize>().ok())
            .unwrap_or(0)
    };
    let (at, page) = (number(), number());
    let mut out = Pulled::default();
    if what == "run" {
        into(&mut out, body);
        out.next = chase(since, at + 1);
        return Ok(out);
    }
    let runs = body["workflow_runs"]
        .as_array()
        .ok_or("GitHub's runs could not be read.")?;
    runs.iter().for_each(|run| into(&mut out, run));
    let oldest = runs
        .iter()
        .filter_map(|run| time::parse(text(run, "created_at")))
        .min();
    // All before `from` were seen as they started, so the rest is known.
    let more = runs.len() == per_page(since) && oldest.is_some_and(|oldest| oldest > since.from);
    out.cut = more && page >= pages(since);
    out.next = if more && page < pages(since) {
        list(since, at, page + 1)
    } else {
        list(since, at + 1, 1)
    };
    Ok(out)
}

/// The names of the jobs that failed, of a run's list of them.
pub fn failed(body: &Value) -> Option<String> {
    let jobs = body["jobs"].as_array()?;
    let mut names: Vec<&str> = jobs
        .iter()
        .filter(|job| matches!(text(job, "conclusion"), "failure" | "timed_out"))
        .map(|job| text(job, "name"))
        .collect();
    let more = names.len().saturating_sub(3);
    names.truncate(3);
    let list = names.join(", ");
    match (list.is_empty(), more) {
        (true, _) => None,
        (_, 0) => Some(list),
        _ => Some(format!("{list} and {more} more")),
    }
}
