//! The wiki loop (plans/commonplace.md 3.5): an agent ingests a `raw/`
//! source, answers a question, or lints the wiki, and each run becomes one
//! `log.md` entry and one git commit that a person reviews whole.
//!
//! The agent writes `wiki/` and `index.md` itself (the `acp` provider's
//! `within` keeps it to them) and drafts what it would change in a person's
//! page under the run's drafts folder. While a run goes, the external sweep
//! leaves those paths alone (anything else, `log.md` included, is the
//! person's and is swept as theirs before the run is recorded, taken back or
//! salvaged); when it ends the provider takes
//! back what the agent may not change (a page marked `owner: human`, text a
//! person wrote), turns that and the drafts into the vault's proposals
//! (`crate::proposals`, grouped by the run), adds the log entry, and commits
//! the rest as the assistant's.
//!
//! Messages, only from `[settings] editors`, each answered `{ reply, action
//! = "wiki", ok, ... | error }`:
//! - `wiki = { begin = { op, title } }`: `op` is `ingest`, `query`, `lint`
//!   or `brief` (a briefing on the topic `title`); answered with `run` and
//!   `drafts`, the folder (from the vault) the agent drafts changes to a
//!   person's pages in, under their own paths, and for `brief` and `lint`
//!   `briefing`, the path without extension its briefing goes to.
//! - `wiki = { finish = run, abandon? }`: the run's record as `record`; a
//!   query, or an abandoned run, that changed nothing leaves no trace
//!   (`dropped = true`).
//! - `wiki = { file_back = { question, answer } }`: the answer as a wiki
//!   page, listed in `index.md`, logged and committed.
//! - `wiki = { accept = run, reviewed = { id } }` applies the proposals the
//!   person saw (as theirs; one the run gained since stays pending);
//!   `{ reject = run }` takes the run back and drops them; `{ undo = run }`
//!   takes back an accepted run and the proposals it applied. Text changed since is left
//!   as it is, and the answer's `warnings` say so.
//!
//! Views: `wiki-runs` (the runs, newest first), `wiki-run` (`run`: one run
//! with each page's diff) and `lint` (what the engine finds itself:
//! orphans, links to nowhere, wiki pages with no `raw/` source or a stale
//! `checked:` date).

use {
    super::session::VaultSession,
    crate::{
        Actor, Error, History, Saved, briefing, proposals,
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

pub(super) mod held;
#[cfg(test)]
mod tests;
mod view;

pub(super) use view::view;

/// Where the runs are kept, in the vault's own folder (not synced by git).
const RUNS: &str = ".commonplace/wiki/runs.json";

/// A running run's own folder, holding its `drafts/`: transient, deleted
/// as the run ends.
const RUN_DIRS: &str = ".commonplace/runs";

/// Runs kept, oldest dropped first.
const MAX_RUNS: usize = 50;

/// Drafts one run may make, and the largest.
const MAX_DRAFTS: usize = 40;
const MAX_DRAFT: u64 = 512 * 1024;

/// Who proposals from a run are by.
const BY: &str = "assistant";

/// A run still marked going after this long was cut short (the app quit).
const RUN_TIMEOUT_MS: u64 = 60 * 60 * 1000;

/// Commits searched back for a run's own, as the app reopens after
/// quitting between recording a run and marking it done.
const FIND_COMMIT: usize = 64;

/// Rows the lint view lists per finding.
const LINT_ROWS: usize = 50;

/// A change a run proposed; its text waits in the vault's proposals until
/// the run is decided.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Proposed {
    /// Its id in the vault's proposals.
    #[serde(default)]
    pub id: String,
    pub path: String,
    /// A page that does not exist yet.
    #[serde(default)]
    pub new: bool,
    #[serde(default)]
    pub applied: bool,
    /// Once applied: the commit before the accept that applied it, and that
    /// accept's own, which undo puts it back between.
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub commit: Option<String>,
    /// Which accept applied it, from 1: undo goes newest first.
    #[serde(default)]
    pub round: u32,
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
    /// The commit as it began, which its drafts are proposed against.
    #[serde(default)]
    pub start: Option<String>,
    /// The commit before its own, and its own.
    pub parent: Option<String>,
    pub commit: Option<String>,
    /// The commit applying its proposals, and the one before that.
    pub accept_parent: Option<String>,
    pub accepted: Option<String>,
    pub pages: Vec<Touched>,
    pub proposals: Vec<Proposed>,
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
    // The oldest decided runs go first: one still waiting on the person
    // stays reachable however many come after it.
    while runs.len() > MAX_RUNS {
        let Some(at) = runs
            .iter()
            .position(|run| !matches!(run.status.as_str(), "review" | "running"))
        else {
            break;
        };
        runs.remove(at);
    }
    store(root, runs)
}

/// Writes the runs as they are, none dropped.
fn store(root: &Path, runs: &[Run]) -> Result<(), Error> {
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
        let reviewed: Vec<&str> = message
            .get("reviewed")
            .and_then(Value::as_array)
            .map(|ids| ids.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        accept(vault, &mut runs, id, &reviewed)?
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
    if !matches!(op, "brief" | "ingest" | "lint" | "query") {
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
        // Recorded before anything else here can fail.
        save(vault.root(), runs)?;
    }
    // What was changed elsewhere before the run is not the run's.
    vault.absorb_external()?;
    let id = format!("w{now}");
    let drafts = drafts_folder(&id);
    fs::create_dir_all(vault.root().join(&drafts))?;
    vault.hold_wiki(true);
    runs.push(Run {
        id: id.clone(),
        op: op.to_string(),
        title: title.to_string(),
        day: today.to_string(),
        started_ms: now,
        status: "running".to_string(),
        start: history(vault)?.head_oid()?,
        ..Run::default()
    });
    // Where a briefing goes: one is the run's work, or (lint) its report.
    let briefing = match op {
        "brief" => Some(briefing::base_path(vault.root(), today, title)),
        "lint" => Some(briefing::base_path(vault.root(), today, "wiki health")),
        _ => None,
    };
    Ok(json!({ "run": id, "drafts": drafts, "briefing": briefing }))
}

/// The folder run `id` drafts changes to a person's pages in.
fn drafts_folder(id: &str) -> String {
    format!("{RUN_DIRS}/{id}/drafts")
}

/// Deletes run `id`'s own folder and the drafts in it.
fn forget_drafts(vault: &VaultSession, id: &str) {
    let _ = fs::remove_dir_all(vault.root().join(RUN_DIRS).join(id));
}

/// The run's pending proposals, as its record lists them.
fn pending(vault: &VaultSession, id: &str) -> Result<Vec<Proposed>, Error> {
    Ok(proposals::proposal_files(vault.root(), Some(id))?
        .into_iter()
        .map(|(_, proposal)| Proposed {
            id: proposal.id,
            path: proposal.path,
            new: proposal.base.is_none(),
            ..Proposed::default()
        })
        .collect())
}

/// Settles what the agent wrote in the paths it may write, against `head`:
/// a page a person owns, or an edit the authorship locks refuse, goes back
/// to how it was and the agent's version becomes a proposal of run `id`.
/// A page whose check fails is refused too. Returns the pages it keeps.
fn settle(
    vault: &VaultSession,
    id: &str,
    head: &Option<String>,
    warnings: &mut Vec<String>,
) -> Result<Vec<Touched>, Error> {
    let history = history(vault)?;
    let mut pages = Vec::new();
    for path in history.dirty_paths()? {
        if !wiki::agent_writes(&path) || !(crate::is_note(&path) || briefing::is_html(&path)) {
            continue;
        }
        let before = match head {
            Some(head) => history.read(head, &path)?,
            None => None,
        };
        let after = read(vault, &path)?;
        // A briefing's HTML is its companion's: a person's when that is.
        let companion = match (briefing::companion_of(&path), head) {
            (Some(companion), Some(head)) if briefing::is_html(&path) => {
                history.read(head, &companion)?
            },
            _ => None,
        };
        let theirs = companion.as_deref().is_some_and(wiki::owned_by_human);
        if theirs && before.is_none() {
            if let Some(after) = &after {
                fs::remove_file(crate::vault_file(vault.root(), &path)?)?;
                let why =
                    "The agent's briefing, kept aside: its companion is marked `owner: human`";
                proposals::propose_at(vault.root(), &path, after, None, why, BY, Some(id))?;
                warnings.push(format!(
                    "{path}: kept as a proposal, its companion is the person's"
                ));
            }
            continue;
        }
        if let Some(before) = &before {
            let refused = if wiki::owned_by_human(before) {
                Some("it is marked `owner: human`".to_string())
            } else if theirs {
                Some("its companion is marked `owner: human`".to_string())
            } else {
                let after = after.as_deref().unwrap_or("");
                match history.locks(&path) {
                    Ok(locks) => locks
                        .check_edit(&path, before, after)
                        .err()
                        .map(|error| error.to_string()),
                    Err(error) => Some(format!("its authorship could not be checked: {error}")),
                }
            };
            if let Some(reason) = refused {
                // Back as it was; what the agent wrote waits for the person.
                vault.write_unrecorded(&path, before, None)?;
                let kept = if let Some(after) = after {
                    proposals::propose_at(
                        vault.root(),
                        &path,
                        &after,
                        Some(before),
                        &format!("The agent's change, kept aside: {reason}"),
                        BY,
                        Some(id),
                    )?;
                    "kept as a proposal"
                } else {
                    // Only a person deletes a page they hold writing in.
                    "the agent deleted it; put back, since only you delete it"
                };
                warnings.push(format!("{path}: {kept}, {reason}"));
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
            warnings.extend(briefing::problems(vault.root(), &path, after));
        }
        pages.push(Touched {
            path,
            change: change.to_string(),
        });
    }
    Ok(pages)
}

fn finish(
    vault: &VaultSession,
    runs: &mut [Run],
    id: &str,
    abandon: bool,
    today: &str,
) -> Result<Value, Error> {
    let at = runs
        .iter()
        .position(|run| run.id == id && run.status == "running")
        .ok_or_else(|| Error::Invalid(format!("no wiki run {id} going")))?;
    // What a person changed elsewhere meanwhile (log.md, their notes) is
    // theirs, recorded before the run's commit can take it in.
    vault.absorb_external()?;
    let head = history(vault)?.head_oid()?;
    let mut warnings = Vec::new();
    let mut pages = settle(vault, id, &head, &mut warnings)?;
    let message = wiki::commit_message(&runs[at].op, &runs[at].title);
    // A run cut short leaves its drafts unproposed.
    if !abandon {
        let reason = format!("Drafted by the run {message}");
        propose_drafts(vault, id, &runs[at].start, &reason, &mut warnings)?;
    }
    forget_drafts(vault, id);
    let proposals = pending(vault, id)?;
    let changed = pages.iter().any(|page| page.path != "log.md") || !proposals.is_empty();
    // What it tried and was refused (a page it deleted) is shown too.
    let noted = changed || !warnings.is_empty();
    if !noted && (abandon || runs[at].op == "query") {
        runs[at].status = "dropped".to_string();
        return Ok(json!({ "dropped": true, "run": id }));
    }
    let mut proposed: Vec<String> = proposals.iter().map(|p| p.path.clone()).collect();
    proposed.sort();
    proposed.dedup();
    let entry = wiki::log_entry(today, &runs[at].op, &runs[at].title, &pages, &proposed);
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
    let run = &mut runs[at];
    run.parent = head;
    run.pages = pages;
    run.proposals = proposals;
    run.entry = entry;
    run.warnings = warnings;
    // Recorded, still going, before the commit: should the app quit between
    // the two, salvage finds the commit is the run's and keeps its review.
    store(vault.root(), runs)?;
    let run = &mut runs[at];
    let paths: Vec<&str> = run.pages.iter().map(|page| page.path.as_str()).collect();
    run.commit = vault.commit_run(&paths, Actor::Assistant, &message)?;
    run.status = if noted {
        "review"
    } else {
        "accepted"
    }
    .to_string();
    Ok(json!({ "record": summary(run) }))
}

/// Runs still marked going as the vault opens were cut short by the app
/// quitting: what they wrote is the assistant's, kept for review.
/// Saves of its pages a person made meanwhile, kept as the app quit, are
/// written then, as theirs.
pub(super) fn recover(vault: &mut VaultSession) {
    let root = vault.root().to_path_buf();
    let mut runs = load(&root);
    let going: Vec<String> = runs
        .iter()
        .filter(|run| run.status == "running")
        .map(|run| run.id.clone())
        .collect();
    let mut failed = false;
    for id in going {
        failed |= salvage(vault, &mut runs, &id, "the app quit").is_err();
    }
    // Until it is recorded, the sweep must not take it for the person's.
    vault.hold_wiki(failed);
    let _ = save(&root, &mut runs);
    if !failed {
        held::write_kept(vault);
    }
}

/// A run that did not finish: what it wrote in the paths it may write,
/// checked as a finished run's is and committed as the assistant's for
/// review, with no log entry. Its drafts are dropped.
fn salvage(vault: &VaultSession, runs: &mut [Run], id: &str, why: &str) -> Result<(), Error> {
    let Some(run) = runs.iter_mut().find(|run| run.id == id) else {
        return Ok(());
    };
    forget_drafts(vault, id);
    if !run.entry.is_empty() && finished(vault, run)? {
        return Ok(());
    }
    // Held while it works, so the sweep takes only the person's changes;
    // released once the run is recorded, and kept should that fail.
    vault.hold_wiki(true);
    vault.absorb_external()?;
    let head = history(vault)?.head_oid()?;
    let mut warnings = Vec::new();
    let pages = settle(vault, id, &head, &mut warnings)?;
    let paths: Vec<&str> = pages.iter().map(|page| page.path.as_str()).collect();
    let message = format!("{} (cut short)", wiki::commit_message(&run.op, &run.title));
    run.commit = if paths.is_empty() {
        None
    } else {
        vault.commit_run(&paths, Actor::Assistant, &message)?
    };
    run.parent = head;
    run.proposals = pending(vault, id)?;
    run.status = if run.commit.is_some() || !run.proposals.is_empty() {
        "review"
    } else {
        "interrupted"
    }
    .to_string();
    run.pages = pages;
    run.warnings.push(format!(
        "The run was cut short ({why}): what it wrote is kept as the assistant's, for you to review."
    ));
    run.warnings.extend(warnings);
    vault.hold_wiki(false);
    Ok(())
}

/// For a run `finish` recorded but did not mark done: whether its commit
/// was made (the newest commit changes just its pages), and then marks it
/// for review. When not, its log entry goes, as a cut-short run leaves none.
fn finished(vault: &VaultSession, run: &mut Run) -> Result<bool, Error> {
    let history = history(vault)?;
    let message = wiki::commit_message(&run.op, &run.title);
    let mut meant: Vec<String> = run.pages.iter().map(|page| page.path.clone()).collect();
    meant.sort();
    // Back from the newest commit to the one the run was recorded against:
    // others (a sweep) may have come after its own.
    let mut found = None;
    for entry in history.log_all(FIND_COMMIT, None)? {
        if Some(&entry.oid) == run.parent.as_ref() {
            break;
        }
        if entry.actor != Some(Actor::Assistant) || entry.message.trim() != message {
            continue;
        }
        let mut made: Vec<String> = history
            .changes(&entry.oid)?
            .into_iter()
            .map(|change| change.path)
            .collect();
        made.sort();
        if made == meant {
            found = Some(entry.oid);
            break;
        }
    }
    if found.is_some() {
        run.commit = found;
        let changed = run.pages.iter().any(|page| page.path != "log.md")
            || !run.proposals.is_empty()
            || !run.warnings.is_empty();
        run.status = if changed {
            "review"
        } else {
            "accepted"
        }
        .to_string();
        return Ok(true);
    }
    if let Some(log) = read(vault, "log.md")?
        && let Some(without) = wiki::remove_log_entry(&log, &run.entry)
    {
        vault.write_unrecorded("log.md", &without, None)?;
    }
    run.entry.clear();
    run.warnings.clear();
    Ok(false)
}

/// Turns the pages the agent drafted under the run's folder into proposals
/// of the run, each against the page as it was when the run began (`start`),
/// so accepting merges what a person changed since.
fn propose_drafts(
    vault: &VaultSession,
    id: &str,
    start: &Option<String>,
    reason: &str,
    warnings: &mut Vec<String>,
) -> Result<(), Error> {
    let folder = vault.root().join(drafts_folder(id));
    let history = history(vault)?;
    let mut count = 0;
    for entry in walkdir::WalkDir::new(&folder)
        .follow_links(false)
        .sort_by_file_name()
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
        if count == MAX_DRAFTS || entry.metadata().map_or(true, |meta| meta.len() > MAX_DRAFT) {
            warnings.push(format!("{path}: too many or too large a draft, left out"));
            continue;
        }
        let Ok(text) = fs::read_to_string(entry.path()) else {
            continue;
        };
        let base = match start {
            Some(start) => history.read(start, &path)?,
            None => read(vault, &path)?,
        };
        let current = read(vault, &path)?;
        if current.as_deref() == Some(text.as_str()) {
            continue;
        }
        proposals::propose_at(
            vault.root(),
            &path,
            &text,
            base.as_deref(),
            reason,
            BY,
            Some(id),
        )?;
        count += 1;
    }
    Ok(())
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
    let plain = wiki::summary_of(answer);
    let first_line = if plain.is_empty() {
        question
    } else {
        plain.as_str()
    };
    let index = read(vault, "index.md")?;
    // Listed by the name it got, `Question 2` when the first is taken.
    let name = path
        .strip_prefix("wiki/")
        .and_then(|rest| rest.strip_suffix(".md"))
        .unwrap_or(&title);
    let listed = wiki::index_with(index.as_deref().unwrap_or(""), "Answers", name, first_line);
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

/// Applies the proposals of run `id` that are in `reviewed` (those the
/// person saw), oldest first, each as their edit merged with what changed in
/// the page since. The first that fails stops it, and the run stays for
/// review with it and the rest waiting, to accept again once that is fixed.
fn accept(
    vault: &VaultSession,
    runs: &mut [Run],
    id: &str,
    reviewed: &[&str],
) -> Result<Value, Error> {
    let run = find(runs, id, "review")?;
    if vault.wiki_held() {
        return Err(Error::Invalid(
            "a wiki run is going; decide this one once it ends".to_string(),
        ));
    }
    // What a person changed elsewhere is recorded first, so undo puts back
    // their text and not an older one.
    vault.absorb_external()?;
    let parent = history(vault)?.head_oid()?;
    if run.accept_parent.is_none() {
        run.accept_parent = parent.clone();
    }
    let message = format!("Accept {}", wiki::commit_message(&run.op, &run.title));
    let mut applied: Vec<String> = Vec::new();
    let mut failed = false;
    for (file, proposal) in proposals::proposal_files(vault.root(), Some(id))? {
        // Only what the review showed, and only the run's own: one it did
        // not record could not be taken back with it.
        let listed = run.proposals.iter().any(|p| p.id == proposal.id);
        if !listed || !reviewed.contains(&proposal.id.as_str()) {
            continue;
        }
        let done = match &proposal.base {
            _ if let Err(error) = proposals::check_fits(vault.root(), &proposal) => Err(error),
            None if vault.root().join(&proposal.path).exists() => {
                Err(Error::Exists(proposal.path.clone()))
            },
            None => vault
                .create_as(&proposal.path, &proposal.text, Actor::You)
                .map(|_| None),
            Some(base) => vault
                .write_as(
                    &proposal.path,
                    &proposal.text,
                    Some(base),
                    "wiki",
                    Actor::You,
                    &message,
                )
                .map(|saved| match saved {
                    Saved::Conflict { copy, .. } => Some(copy),
                    _ => None,
                }),
        };
        match done {
            Ok(copy) => {
                proposals::remove(&file)?;
                if let Some(copy) = copy {
                    run.warnings.push(format!(
                        "{}: changed since in the same place; your version is kept as {copy}",
                        proposal.path
                    ));
                }
                applied.push(proposal.id);
            },
            Err(error) => {
                run.warnings.push(format!(
                    "{}: not applied ({error}); it and the rest wait for you to accept again",
                    proposal.path
                ));
                failed = true;
                break;
            },
        }
    }
    let head = history(vault)?.head_oid()?;
    let round = run.proposals.iter().map(|p| p.round).max().unwrap_or(0) + 1;
    for proposal in run.proposals.iter_mut() {
        if applied.contains(&proposal.id) {
            proposal.applied = true;
            proposal.parent = parent.clone();
            proposal.commit = head.clone();
            proposal.round = round;
        }
    }
    run.accepted = head;
    if !failed {
        run.status = "accepted".to_string();
    }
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
    if vault.wiki_held() {
        return Err(Error::Invalid(
            "a wiki run is going; decide this one once it ends".to_string(),
        ));
    }
    // What a person changed elsewhere is recorded as theirs first, so the
    // take-back's commit holds only what it puts back.
    vault.absorb_external()?;
    let history = history(vault)?;
    let mut warnings = Vec::new();
    let mut revert = |touched: &mut Vec<String>,
                      path: &str,
                      commit: &Option<String>,
                      parent: &Option<String>|
     -> Result<(), Error> {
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
    let verb = if to == "rejected" {
        "Reject"
    } else {
        "Undo"
    };
    let message = format!("{verb} {}", wiki::commit_message(&run.op, &run.title));
    // The person's pages first, as they were before the proposals they
    // accepted, the newest accept first, each page once per accept; then
    // the run's own pages, as they were before it. Each group is committed
    // before the next is written, credited to whose text it puts back, since
    // authorship decides what the agent may edit later: the person's own
    // pages are theirs, and the run's pages go back to text the assistant
    // was free to write, which a commit of the person's would lock it out of.
    let mut applied: Vec<&Proposed> = run.proposals.iter().filter(|p| p.applied).collect();
    applied.sort_by_key(|p| std::cmp::Reverse(p.round));
    let mut theirs: Vec<String> = Vec::new();
    let mut done: Vec<(u32, &str)> = Vec::new();
    for proposal in applied {
        if done.contains(&(proposal.round, proposal.path.as_str())) {
            continue;
        }
        done.push((proposal.round, proposal.path.as_str()));
        let (commit, parent) = if proposal.commit.is_some() {
            (&proposal.commit, &proposal.parent)
        } else {
            (&run.accepted, &run.accept_parent)
        };
        revert(&mut theirs, &proposal.path, commit, parent)?;
    }
    theirs.sort();
    theirs.dedup();
    let paths: Vec<&str> = theirs.iter().map(String::as_str).collect();
    vault.commit_run(&paths, Actor::You, &message)?;
    let mut touched: Vec<String> = Vec::new();
    for page in run.pages.iter().filter(|page| page.path != "log.md") {
        revert(&mut touched, &page.path, &run.commit, &run.parent)?;
    }
    // What still waits is dropped with the run.
    for (file, _) in proposals::proposal_files(vault.root(), Some(id))? {
        proposals::remove(&file)?;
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
    let paths: Vec<&str> = touched.iter().map(String::as_str).collect();
    vault.commit_run(&paths, Actor::Assistant, &message)?;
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
        "proposals": run.proposals,
        "warnings": run.warnings,
    })
}
