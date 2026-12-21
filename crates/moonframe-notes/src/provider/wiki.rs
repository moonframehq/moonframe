//! The wiki loop (plans/commonplace.md 3.5): an agent ingests a `raw/`
//! source, answers a question, or lints the wiki, and each run becomes one
//! `log.md` entry and one git commit that a person reviews whole.
//!
//! The agent writes `wiki/`, `index.md` and `log.md` itself (the `acp`
//! provider's `within` keeps it to them) and puts what it would change in a
//! person's page under the run's proposals folder. While a run goes, the
//! external sweep leaves those paths alone; when it ends the provider takes
//! back what the agent may not change (a page marked `owner: human`, text a
//! person wrote) as proposals, adds the log entry, and commits the rest as
//! the assistant's.
//!
//! Messages, only from `[settings] editors`, each answered `{ reply, action
//! = "wiki", ok, ... | error }`:
//! - `wiki = { begin = { op, title } }`: `op` is `ingest`, `query` or
//!   `lint`; answered with `run` and `proposals`, the folder (from the
//!   vault) the agent puts proposed pages in, under their own paths.
//! - `wiki = { finish = run, abandon? }`: the run's record as `record`; a
//!   query, or an abandoned run, that changed nothing leaves no trace
//!   (`dropped = true`).
//! - `wiki = { file_back = { question, answer } }`: the answer as a wiki
//!   page, listed in `index.md`, logged and committed.
//! - `wiki = { accept = run }` applies its proposals (as the person's);
//!   `{ reject = run }` takes the run back; `{ undo = run }` takes back an
//!   accepted run and the proposals it applied. Text changed since is left
//!   as it is, and the answer's `warnings` say so.
//!
//! Views: `wiki-runs` (the runs, newest first), `wiki-run` (`run`: one run
//! with each page's diff) and `lint` (what the engine finds itself:
//! orphans, links to nowhere, wiki pages with no `raw/` source or a stale
//! `checked:` date).

use {
    super::session::VaultSession,
    crate::{
        Actor, Error, History, Index,
        wiki::{self, Touched},
    },
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::{
        fs,
        path::Path,
        time::{SystemTime, UNIX_EPOCH},
    },
};

#[cfg(test)]
mod tests;

/// Where the runs are kept, in the vault's own folder (not synced by git).
const RUNS: &str = ".commonplace/wiki/runs.json";

/// Where agents put the pages they propose, a folder per run.
const PROPOSALS: &str = ".commonplace/proposals";

/// Runs kept, oldest dropped first.
const MAX_RUNS: usize = 50;

/// Proposals one run may make, and the largest.
const MAX_PROPOSALS: usize = 40;
const MAX_PROPOSAL: u64 = 512 * 1024;

/// A run still marked going after this long was cut short (the app quit).
const RUN_TIMEOUT_MS: u64 = 60 * 60 * 1000;

/// Rows the lint view lists per finding.
const LINT_ROWS: usize = 50;

/// A change to a person's page, waiting for them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Proposal {
    pub path: String,
    /// The page as it was when proposed; None for a page that is new.
    pub base: Option<String>,
    /// The proposed text, dropped once the run is decided.
    pub text: Option<String>,
    #[serde(default)]
    pub applied: bool,
}

/// One run of the loop.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Run {
    pub id: String,
    pub op: String,
    pub title: String,
    pub day: String,
    pub started_ms: u64,
    /// `running`, `review`, `accepted`, `rejected`, `undone`, `interrupted`.
    pub status: String,
    /// The commit before it, and its own.
    pub parent: Option<String>,
    pub commit: Option<String>,
    /// The commit applying its proposals, and the one before that.
    pub accept_parent: Option<String>,
    pub accepted: Option<String>,
    pub pages: Vec<Touched>,
    pub proposals: Vec<Proposal>,
    /// Its `log.md` entry, as written.
    pub entry: String,
    pub warnings: Vec<String>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

fn load(root: &Path) -> Vec<Run> {
    fs::read(root.join(RUNS))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save(root: &Path, runs: &mut Vec<Run>) -> Result<(), Error> {
    if runs.len() > MAX_RUNS {
        let extra = runs.len() - MAX_RUNS;
        runs.drain(..extra);
    }
    let file = root.join(RUNS);
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let bytes = serde_json::to_vec(runs).map_err(|error| Error::Invalid(error.to_string()))?;
    crate::write::atomic_write(&file, &bytes)
}

fn history(vault: &VaultSession) -> Result<&History, Error> {
    vault
        .history()
        .ok_or_else(|| Error::Invalid("the vault has no history".to_string()))
}

/// A vault file's text, None when there is none.
fn read(vault: &VaultSession, path: &str) -> Result<Option<String>, Error> {
    match vault.read(path) {
        Ok(text) => Ok(Some(text)),
        Err(Error::NotFound(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

/// Acts on `message` (the `wiki` table) for an editor.
pub(super) fn act(vault: &VaultSession, message: &Value, today: &str) -> Result<Value, Error> {
    let root = vault.root().to_path_buf();
    let mut runs = load(&root);
    let answer = if let Some(begin) = message.get("begin") {
        self::begin(
            vault,
            &mut runs,
            text(begin, "op"),
            text(begin, "title"),
            today,
        )?
    } else if let Some(id) = message.get("finish").and_then(Value::as_str) {
        let abandon = message.get("abandon").and_then(Value::as_bool) == Some(true);
        if !runs
            .iter()
            .any(|run| run.id == id && run.status == "running")
        {
            return Err(Error::Invalid(format!("no wiki run {id} going")));
        }
        let finished = match finish(vault, &mut runs, id, abandon, today) {
            Ok(finished) => finished,
            // Fails closed: what the agent wrote is committed as the
            // assistant's, for review; should that fail too, the hold stays,
            // so the sweep never credits the agent's text to the person.
            Err(error) => {
                salvage(vault, &mut runs, id, &error.to_string())?;
                save(&root, &mut runs)?;
                vault.hold_wiki(false);
                return Err(error);
            },
        };
        vault.hold_wiki(false);
        let _ = vault.absorb_external();
        finished
    } else if let Some(back) = message.get("file_back") {
        file_back(
            vault,
            &mut runs,
            text(back, "question"),
            text(back, "answer"),
            today,
        )?
    } else if let Some(id) = message.get("accept").and_then(Value::as_str) {
        accept(vault, &mut runs, id)?
    } else if let Some(id) = message.get("reject").and_then(Value::as_str) {
        take_back(vault, &mut runs, id, "review", "rejected")?
    } else if let Some(id) = message.get("undo").and_then(Value::as_str) {
        take_back(vault, &mut runs, id, "accepted", "undone")?
    } else {
        return Err(Error::Invalid("unknown wiki message".to_string()));
    };
    save(&root, &mut runs)?;
    Ok(answer)
}

fn begin(
    vault: &VaultSession,
    runs: &mut Vec<Run>,
    op: &str,
    title: &str,
    today: &str,
) -> Result<Value, Error> {
    if !matches!(op, "ingest" | "query" | "lint") {
        return Err(Error::Invalid(format!("no wiki operation {op:?}")));
    }
    if title.is_empty() || title.len() > 400 {
        return Err(Error::Invalid("a run needs a title".to_string()));
    }
    let now = now_ms();
    let going: Vec<String> = runs
        .iter()
        .filter(|run| run.status == "running")
        .map(|run| run.id.clone())
        .collect();
    for id in going {
        let run = runs.iter().find(|run| run.id == id);
        if let Some(run) = run
            && now.saturating_sub(run.started_ms) < RUN_TIMEOUT_MS
            && vault.wiki_held()
        {
            return Err(Error::Invalid(format!(
                "the {} run \"{}\" is still going",
                run.op, run.title
            )));
        }
        salvage(vault, runs, &id, "it never finished")?;
    }
    // What was changed elsewhere before the run is not the run's.
    vault.absorb_external()?;
    let id = format!("w{now}");
    let proposals = format!("{PROPOSALS}/{id}");
    fs::create_dir_all(vault.root().join(&proposals))?;
    vault.hold_wiki(true);
    runs.push(Run {
        id: id.clone(),
        op: op.to_string(),
        title: title.to_string(),
        day: today.to_string(),
        started_ms: now,
        status: "running".to_string(),
        ..Run::default()
    });
    Ok(json!({ "run": id, "proposals": proposals }))
}

fn finish(
    vault: &VaultSession,
    runs: &mut [Run],
    id: &str,
    abandon: bool,
    today: &str,
) -> Result<Value, Error> {
    let run = runs
        .iter_mut()
        .find(|run| run.id == id && run.status == "running")
        .ok_or_else(|| Error::Invalid(format!("no wiki run {id} going")))?;
    let history = history(vault)?;
    let head = history.head_oid()?;
    let mut warnings = Vec::new();
    let mut proposals = gather_proposals(vault, id, &mut warnings);
    let mut pages = Vec::new();
    for path in history.dirty_paths()? {
        if !wiki::agent_writes(&path) || !crate::is_note(&path) {
            continue;
        }
        let before = match &head {
            Some(head) => history.read(head, &path)?,
            None => None,
        };
        let after = read(vault, &path)?;
        if let Some(before) = &before {
            let refused = if wiki::owned_by_human(before) {
                Some("it is marked `owner: human`".to_string())
            } else {
                let after = after.as_deref().unwrap_or("");
                history
                    .locks(&path)?
                    .check_edit(&path, before, after)
                    .err()
                    .map(|error| error.to_string())
            };
            if let Some(reason) = refused {
                // Back as it was; what the agent wrote waits for the person.
                vault.write_unrecorded(&path, before, None)?;
                if let Some(after) = after {
                    proposals.push(Proposal {
                        path: path.clone(),
                        base: Some(before.clone()),
                        text: Some(after),
                        applied: false,
                    });
                }
                warnings.push(format!("{path}: kept as a proposal, {reason}"));
                continue;
            }
        }
        let change = match (&before, &after) {
            (None, _) => "added",
            (Some(_), None) => "deleted",
            (Some(_), Some(_)) => "modified",
        };
        if let Some(after) = &after {
            warnings.extend(wiki::provenance_problems(&path, after));
        }
        pages.push(Touched {
            path,
            change: change.to_string(),
        });
    }
    let _ = fs::remove_dir_all(vault.root().join(PROPOSALS).join(id));
    let changed = pages.iter().any(|page| page.path != "log.md") || !proposals.is_empty();
    if !changed && (abandon || run.op == "query") {
        run.status = "dropped".to_string();
        return Ok(json!({ "dropped": true, "run": id }));
    }
    let proposed: Vec<String> = proposals.iter().map(|p| p.path.clone()).collect();
    let entry = wiki::log_entry(today, &run.op, &run.title, &pages, &proposed);
    let log = read(vault, "log.md")?;
    vault.write_unrecorded(
        "log.md",
        &wiki::append_log(log.as_deref().unwrap_or(""), &entry),
        None,
    )?;
    if !pages.iter().any(|page| page.path == "log.md") {
        pages.push(Touched {
            path: "log.md".to_string(),
            change: if log.is_some() {
                "modified"
            } else {
                "added"
            }
            .to_string(),
        });
    }
    let paths: Vec<&str> = pages.iter().map(|page| page.path.as_str()).collect();
    run.commit = vault.commit_run(
        &paths,
        Actor::Assistant,
        &wiki::commit_message(&run.op, &run.title),
    )?;
    run.parent = head;
    run.pages = pages;
    run.proposals = proposals;
    run.entry = entry;
    run.warnings = warnings;
    run.status = if changed {
        "review"
    } else {
        "accepted"
    }
    .to_string();
    Ok(json!({ "record": summary(run) }))
}

/// Runs still marked going as the vault opens were cut short by the app
/// quitting: what they wrote is the assistant's, kept for review.
pub(super) fn recover(vault: &VaultSession) {
    let root = vault.root().to_path_buf();
    let mut runs = load(&root);
    let going: Vec<String> = runs
        .iter()
        .filter(|run| run.status == "running")
        .map(|run| run.id.clone())
        .collect();
    if going.is_empty() {
        return;
    }
    let mut failed = false;
    for id in going {
        failed |= salvage(vault, &mut runs, &id, "the app quit").is_err();
    }
    // Until it is recorded, the sweep must not take it for the person's.
    vault.hold_wiki(failed);
    let _ = save(&root, &mut runs);
}

/// A run that did not finish: everything it may write that differs from
/// the last commit, committed as the assistant's and left for review, with
/// no log entry and no proposals.
fn salvage(vault: &VaultSession, runs: &mut [Run], id: &str, why: &str) -> Result<(), Error> {
    let Some(run) = runs.iter_mut().find(|run| run.id == id) else {
        return Ok(());
    };
    let _ = fs::remove_dir_all(vault.root().join(PROPOSALS).join(id));
    let history = history(vault)?;
    let head = history.head_oid()?;
    let mut pages = Vec::new();
    for path in history.dirty_paths()? {
        if !wiki::agent_writes(&path) || !crate::is_note(&path) {
            continue;
        }
        let before = match &head {
            Some(head) => history.read(head, &path)?.is_some(),
            None => false,
        };
        let after = vault.root().join(&path).exists();
        let change = match (before, after) {
            (false, _) => "added",
            (true, false) => "deleted",
            (true, true) => "modified",
        };
        pages.push(Touched {
            path,
            change: change.to_string(),
        });
    }
    let paths: Vec<&str> = pages.iter().map(|page| page.path.as_str()).collect();
    let message = format!("{} (cut short)", wiki::commit_message(&run.op, &run.title));
    run.commit = if paths.is_empty() {
        None
    } else {
        vault.commit_run(&paths, Actor::Assistant, &message)?
    };
    run.parent = head;
    run.status = if run.commit.is_some() {
        "review"
    } else {
        "interrupted"
    }
    .to_string();
    run.pages = pages;
    run.proposals.clear();
    run.warnings.push(format!(
        "The run was cut short ({why}): what it wrote is kept as the assistant's, for you to review."
    ));
    Ok(())
}

/// The pages the agent proposed under the run's folder, each against the
/// page it would replace.
fn gather_proposals(vault: &VaultSession, id: &str, warnings: &mut Vec<String>) -> Vec<Proposal> {
    let folder = vault.root().join(PROPOSALS).join(id);
    let mut found = Vec::new();
    for entry in walkdir::WalkDir::new(&folder)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
    {
        let Ok(rest) = entry.path().strip_prefix(&folder) else {
            continue;
        };
        let path = rest.to_string_lossy().replace('\\', "/");
        if crate::vault_file(vault.root(), &path).is_err() || path.starts_with('.') {
            warnings.push(format!("{path}: not a page of the vault, left out"));
            continue;
        }
        if found.len() == MAX_PROPOSALS
            || entry
                .metadata()
                .map_or(true, |meta| meta.len() > MAX_PROPOSAL)
        {
            warnings.push(format!(
                "{path}: too many or too large a proposal, left out"
            ));
            continue;
        }
        let Ok(text) = fs::read_to_string(entry.path()) else {
            continue;
        };
        let base = read(vault, &path).ok().flatten();
        if base.as_deref() == Some(text.as_str()) {
            continue;
        }
        found.push(Proposal {
            path,
            base,
            text: Some(text),
            applied: false,
        });
    }
    found
}

fn file_back(
    vault: &VaultSession,
    runs: &mut Vec<Run>,
    question: &str,
    answer: &str,
    today: &str,
) -> Result<Value, Error> {
    if question.is_empty() || answer.is_empty() {
        return Err(Error::Invalid("nothing to file back".to_string()));
    }
    if vault.wiki_held() {
        return Err(Error::Invalid(
            "a wiki run is going; file it back once it ends".to_string(),
        ));
    }
    vault.absorb_external()?;
    let title = wiki::title_for(question);
    let mut path = format!("wiki/{title}.md");
    let mut n = 2;
    while vault.root().join(&path).exists() {
        path = format!("wiki/{title} {n}.md");
        n += 1;
    }
    let page = wiki::answer_page(question, answer, today);
    vault.write_unrecorded(&path, &page, None)?;
    let first_line = answer
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .unwrap_or(question);
    let index = read(vault, "index.md")?;
    let listed = wiki::index_with(
        index.as_deref().unwrap_or(""),
        "Answers",
        wiki::title_for(question).as_str(),
        first_line,
    );
    vault.write_unrecorded("index.md", &listed, None)?;
    let mut pages = vec![
        Touched {
            path: path.clone(),
            change: "added".to_string(),
        },
        Touched {
            path: "index.md".to_string(),
            change: if index.is_some() {
                "modified"
            } else {
                "added"
            }
            .to_string(),
        },
    ];
    let entry = wiki::log_entry(today, "query", question, &pages, &[]);
    let log = read(vault, "log.md")?;
    vault.write_unrecorded(
        "log.md",
        &wiki::append_log(log.as_deref().unwrap_or(""), &entry),
        None,
    )?;
    pages.push(Touched {
        path: "log.md".to_string(),
        change: if log.is_some() {
            "modified"
        } else {
            "added"
        }
        .to_string(),
    });
    let parent = history(vault)?.head_oid()?;
    let paths: Vec<&str> = pages.iter().map(|page| page.path.as_str()).collect();
    let commit = vault.commit_run(
        &paths,
        Actor::Assistant,
        &wiki::commit_message("query", question),
    )?;
    let run = Run {
        id: format!("w{}", now_ms()),
        op: "query".to_string(),
        title: question.to_string(),
        day: today.to_string(),
        started_ms: now_ms(),
        status: "accepted".to_string(),
        parent,
        commit,
        pages,
        entry,
        ..Run::default()
    };
    let answer = json!({ "record": summary(&run), "path": path });
    runs.push(run);
    Ok(answer)
}

fn accept(vault: &VaultSession, runs: &mut [Run], id: &str) -> Result<Value, Error> {
    let run = find(runs, id, "review")?;
    let mut applied = Vec::new();
    for proposal in &mut run.proposals {
        let Some(text) = proposal.text.take() else {
            continue;
        };
        let current = read(vault, &proposal.path)?;
        let merged = match (&proposal.base, &current) {
            (base, current) if base == current => Some(text),
            (Some(base), Some(current)) => crate::write::merge(base, &text, current),
            _ => None,
        };
        let Some(merged) = merged else {
            run.warnings.push(format!(
                "{}: changed since in the same place, left as it is",
                proposal.path
            ));
            continue;
        };
        vault.write_unrecorded(&proposal.path, &merged, None)?;
        proposal.applied = true;
        applied.push(proposal.path.clone());
    }
    if !applied.is_empty() {
        run.accept_parent = history(vault)?.head_oid()?;
        let paths: Vec<&str> = applied.iter().map(String::as_str).collect();
        let message = format!("Accept {}", wiki::commit_message(&run.op, &run.title));
        run.accepted = vault.commit_run(&paths, Actor::You, &message)?;
    }
    run.status = "accepted".to_string();
    Ok(json!({ "record": summary(run), "warnings": run.warnings }))
}

/// Takes a run in state `from` back: its pages as they were before it (each
/// only while it is as the run left it), its log entry out of `log.md`, and
/// the proposals it applied; all as one commit of the person's.
fn take_back(
    vault: &VaultSession,
    runs: &mut [Run],
    id: &str,
    from: &str,
    to: &str,
) -> Result<Value, Error> {
    let run = find(runs, id, from)?;
    let history = history(vault)?;
    let mut warnings = Vec::new();
    let mut touched: Vec<String> = Vec::new();
    let mut revert =
        |path: &str, commit: &Option<String>, parent: &Option<String>| -> Result<(), Error> {
            let Some(commit) = commit else {
                return Ok(());
            };
            if history.read(commit, path)? != read(vault, path)? {
                warnings.push(format!("{path} changed since, left as it is"));
                return Ok(());
            }
            match parent
                .as_ref()
                .map(|parent| history.read(parent, path))
                .transpose()?
                .flatten()
            {
                Some(before) => {
                    vault.write_unrecorded(path, &before, None)?;
                },
                None => fs::remove_file(crate::vault_file(vault.root(), path)?)?,
            }
            touched.push(path.to_string());
            Ok(())
        };
    for page in run.pages.iter().filter(|page| page.path != "log.md") {
        revert(&page.path, &run.commit, &run.parent)?;
    }
    for proposal in run.proposals.iter().filter(|proposal| proposal.applied) {
        revert(&proposal.path, &run.accepted, &run.accept_parent)?;
    }
    if run.entry.is_empty() {
        // A run cut short left no entry.
    } else if let Some(log) = read(vault, "log.md")? {
        match wiki::remove_log_entry(&log, &run.entry) {
            Some(without) => {
                vault.write_unrecorded("log.md", &without, None)?;
                touched.push("log.md".to_string());
            },
            None => warnings.push("log.md no longer holds the run's entry".to_string()),
        }
    }
    let verb = if to == "rejected" {
        "Reject"
    } else {
        "Undo"
    };
    let message = format!("{verb} {}", wiki::commit_message(&run.op, &run.title));
    let paths: Vec<&str> = touched.iter().map(String::as_str).collect();
    vault.commit_run(&paths, Actor::You, &message)?;
    for proposal in &mut run.proposals {
        proposal.text = None;
    }
    run.status = to.to_string();
    run.warnings.extend(warnings.iter().cloned());
    Ok(json!({ "record": summary(run), "warnings": warnings }))
}

fn find<'a>(runs: &'a mut [Run], id: &str, status: &str) -> Result<&'a mut Run, Error> {
    runs.iter_mut()
        .find(|run| run.id == id)
        .filter(|run| run.status == status)
        .ok_or_else(|| Error::Invalid(format!("no wiki run {id} waiting to be {status}")))
}

/// A run in a list: what it did, without the texts.
fn summary(run: &Run) -> Value {
    json!({
        "id": run.id,
        "op": run.op,
        "title": run.title,
        "day": run.day,
        "status": run.status,
        "commit": run.commit,
        "pages": run.pages,
        "proposals": run.proposals.iter().map(|p| json!({ "path": p.path, "applied": p.applied, "new": p.base.is_none() })).collect::<Vec<_>>(),
        "warnings": run.warnings,
    })
}

/// The `wiki-runs`, `wiki-run` and `lint` views.
pub(super) fn view(
    root: &Path,
    index: &Index,
    history: Option<&History>,
    kind: &str,
    query: &Value,
    today: &str,
) -> Result<Value, Error> {
    match kind {
        "wiki-runs" => {
            let runs = load(root);
            let rows: Vec<Value> = runs
                .iter()
                .rev()
                .filter(|run| run.status != "dropped")
                .map(summary)
                .collect();
            Ok(json!({ "rows": rows }))
        },
        "wiki-run" => {
            let id = text(query, "run");
            let runs = load(root);
            let Some(run) = runs.iter().find(|run| run.id == id) else {
                return Ok(json!({ "run": id, "missing": true }));
            };
            let mut out = summary(run);
            let at = |oid: &Option<String>, path: &str| -> String {
                oid.as_ref()
                    .and_then(|oid| history?.read(oid, path).ok().flatten())
                    .unwrap_or_default()
            };
            let pages: Vec<Value> = run
                .pages
                .iter()
                .map(|page| json!({ "path": page.path, "change": page.change, "diff": wiki::diff(&at(&run.parent, &page.path), &at(&run.commit, &page.path)) }))
                .collect();
            let proposals: Vec<Value> = run
                .proposals
                .iter()
                .map(|p| {
                    let diff = match &p.text {
                        Some(text) => wiki::diff(p.base.as_deref().unwrap_or(""), text),
                        None if p.applied => wiki::diff(&at(&run.accept_parent, &p.path), &at(&run.accepted, &p.path)),
                        None => Vec::new(),
                    };
                    json!({ "path": p.path, "applied": p.applied, "new": p.base.is_none(), "diff": diff })
                })
                .collect();
            out["pages"] = json!(pages);
            out["proposals"] = json!(proposals);
            Ok(out)
        },
        _ => lint(index, today),
    }
}

/// What the engine finds wrong with the wiki without an agent.
fn lint(index: &Index, today: &str) -> Result<Value, Error> {
    let mut unsourced = Vec::new();
    let mut stale = Vec::new();
    for page in index.provenance("wiki", 2_000)? {
        let row = json!({ "path": page.path, "title": page.title, "checked": page.checked });
        if !page.sourced && unsourced.len() < LINT_ROWS {
            unsourced.push(row.clone());
        }
        let old = page
            .checked
            .as_deref()
            .is_none_or(|day| wiki::stale(day, today));
        if old && stale.len() < LINT_ROWS {
            stale.push(row);
        }
    }
    Ok(json!({
        "orphans": index.orphans("wiki", LINT_ROWS)?,
        "unresolved": index.unresolved(LINT_ROWS)?,
        "unsourced": unsourced,
        "stale": stale,
        "stale_days": wiki::STALE_DAYS,
    }))
}
