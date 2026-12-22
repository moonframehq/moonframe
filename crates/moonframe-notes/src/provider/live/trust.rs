//! Which live blocks run without asking: those the person wrote, by the
//! vault's history (the whole fence brought in by a save of `you`'s in the
//! app, every line of it theirs, and the note on disk as history holds it),
//! the app's own stock blocks, and those the person ran once, kept by their
//! source's hash in the app's cache folder, never in the note (VAULT.md 1).
//! A block an agent wrote, or that came by import, sync or an outside
//! editor, shows as code with Run until then.

use {
    crate::Error,
    serde_json::Value,
    std::{
        collections::{BTreeMap, BTreeSet, HashMap},
        fs,
        path::{Path, PathBuf},
        sync::OnceLock,
    },
};

/// The fence a live block is: ` ```commonplace `.
const FENCE: &str = "```commonplace";
/// Approvals kept; past it the oldest go.
const MAX_APPROVED: usize = 4096;
/// Notes whose authorship is remembered between refreshes.
const MAX_CACHED: usize = 64;
/// The file approvals are kept in, beside the index.
const FILE: &str = "live-approved.json";

/// The stock blocks the starter vault holds (the app's own code).
const STOCK: &str = include_str!("../starter/Live blocks.md");

/// The source of each closed ` ```commonplace ` fence in `text`, in order:
/// the lines between its fences, each with its line break, as note-page
/// hands them to `ui.luau`.
pub(in crate::provider) fn fences(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut open: Option<String> = None;
    let mut other_fence = false;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end();
        let lead = bare.trim_start();
        // A fence closes on backticks alone, as in CommonMark.
        let closes = lead.starts_with("```") && lead.trim_start_matches('`').is_empty();
        if let Some(body) = &mut open {
            if closes {
                found.push(std::mem::take(body));
                open = None;
            } else {
                body.push_str(bare);
                body.push('\n');
            }
        } else if other_fence {
            other_fence = !closes;
        } else if lead == FENCE && bare.len() - lead.len() <= 3 {
            open = Some(String::new());
        } else if lead.starts_with("```") {
            other_fence = true;
        }
    }
    found
}

fn stock() -> &'static BTreeSet<String> {
    static STOCK_HASHES: OnceLock<BTreeSet<String>> = OnceLock::new();
    STOCK_HASHES.get_or_init(|| {
        fences(STOCK)
            .iter()
            .map(|source| moonframe_core::source_hash(source))
            .collect()
    })
}

/// What decides whether a block runs, for one vault.
#[derive(Default)]
pub(in crate::provider) struct Trust {
    file: Option<PathBuf>,
    /// Hashes run once, oldest first.
    approved: Vec<String>,
    /// The hashes of a note's fences the person wrote, by note, for its
    /// text's digest.
    written: HashMap<String, (String, Vec<String>)>,
}

impl Trust {
    /// The approvals kept beside `index` (the vault's index file).
    pub(in crate::provider) fn open(index: &Path) -> Self {
        let file = index.with_file_name(FILE);
        let approved = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|hash| is_hash(hash))
            .collect();
        Self {
            file: Some(file),
            approved,
            written: HashMap::new(),
        }
    }

    /// The person ran the block with `hash`: it runs from now on.
    pub(in crate::provider) fn approve(&mut self, hash: &str) -> Result<bool, Error> {
        if !is_hash(hash) {
            return Err(Error::Invalid("not a block's hash".to_string()));
        }
        if self.approved.iter().any(|kept| kept == hash) {
            return Ok(false);
        }
        self.approved.push(hash.to_string());
        if self.approved.len() > MAX_APPROVED {
            self.approved.remove(0);
        }
        if let Some(file) = &self.file {
            let text = serde_json::to_string(&self.approved)
                .map_err(|problem| Error::Invalid(problem.to_string()))?;
            crate::write::atomic_write(file, text.as_bytes())?;
        }
        Ok(true)
    }

    /// The hashes of `text`'s live blocks that run without asking; empty
    /// when it has none.
    pub(in crate::provider) fn runs(
        &mut self,
        #[cfg(feature = "history")] history: Option<&crate::History>,
        path: &str,
        text: &str,
    ) -> Vec<String> {
        if !text.contains(FENCE) {
            return Vec::new();
        }
        let sources = fences(text);
        #[cfg(feature = "history")]
        let written = self.written_by_you(history, path, text, &sources);
        #[cfg(not(feature = "history"))]
        let written: Vec<String> = {
            let _ = path;
            Vec::new()
        };
        let mut runs: Vec<String> = sources
            .iter()
            .map(|source| moonframe_core::source_hash(source))
            .filter(|hash| {
                stock().contains(hash)
                    || written.contains(hash)
                    || self.approved.iter().any(|kept| kept == hash)
            })
            .collect();
        runs.dedup();
        runs
    }

    /// The hashes of `sources` (the fences of `path`, whose text is `text`)
    /// every line of which the person added in the app.
    #[cfg(feature = "history")]
    fn written_by_you(
        &mut self,
        history: Option<&crate::History>,
        path: &str,
        text: &str,
        sources: &[String],
    ) -> Vec<String> {
        let Some(history) = history else {
            return Vec::new();
        };
        // Kept by the text alone: once the text on disk is what history
        // holds, the same text gets the same answer (a block that reads as
        // the person wrote it is their code, whoever saved it since).
        let stamp = crate::digest(text);
        if let Some((kept, hashes)) = self.written.get(path)
            && *kept == stamp
        {
            return hashes.clone();
        }
        // Text history has not taken in yet (an outside edit not swept in)
        // cannot be judged: nothing runs until it is, and nothing is kept.
        let recorded = history
            .head_oid()
            .ok()
            .flatten()
            .and_then(|head| history.read(&head, path).ok().flatten());
        if recorded.as_deref() != Some(text) {
            return Vec::new();
        }
        let hashes = match history.authorship(path, crate::LOCK_HISTORY_DEPTH) {
            Ok(authorship) => {
                let candidates: Vec<String> = sources
                    .iter()
                    .filter(|source| all_yours(&authorship.lines, source))
                    .map(|source| moonframe_core::source_hash(source))
                    .collect();
                introduced_by_you(history, path, candidates)
            },
            Err(problem) => {
                tracing::debug!(%path, %problem, "live blocks: no authorship");
                Vec::new()
            },
        };
        if self.written.len() >= MAX_CACHED {
            self.written.clear();
        }
        self.written
            .insert(path.to_string(), (stamp, hashes.clone()));
        hashes
    }
}

/// Those of `candidates` (block hashes) that a commit the app made for the
/// person brought into `path` whole: present after it and not before. A
/// block someone else cut lines from, or reordered, is new code the person
/// never wrote, though every line of it is theirs.
#[cfg(feature = "history")]
fn introduced_by_you(history: &crate::History, path: &str, candidates: Vec<String>) -> Vec<String> {
    let mut wanted: BTreeSet<String> = candidates.iter().cloned().collect();
    let mut found = BTreeSet::new();
    let log = match history.log_path(path, crate::LOCK_HISTORY_DEPTH, None) {
        Ok(log) => log,
        Err(problem) => {
            tracing::debug!(%path, %problem, "live blocks: no log");
            return Vec::new();
        },
    };
    // The note's blocks at `oid`, read at the path the log followed it to:
    // none when no file is there, `None` when it cannot be read, so
    // nothing is credited on a guess.
    let hashes_at = |oid: &str, at: &str| -> Option<BTreeSet<String>> {
        let text = history.read(oid, at).ok()?;
        Some(
            fences(text.as_deref().unwrap_or_default())
                .iter()
                .map(|source| moonframe_core::source_hash(source))
                .collect(),
        )
    };
    for entry in log {
        if wanted.is_empty() {
            break;
        }
        let at = entry.path.as_deref().unwrap_or(path);
        if entry.moved
            || !typed(&entry.message, at)
            || entry.actor != Some(crate::Actor::You)
            || !history.believes(&entry.oid)
        {
            continue;
        }
        let Some(after) = hashes_at(&entry.oid, at) else {
            continue;
        };
        if !wanted.iter().any(|hash| after.contains(hash)) {
            continue;
        }
        let before = match entry.parent.as_deref() {
            Some(parent) => match hashes_at(parent, at) {
                Some(before) => before,
                None => continue,
            },
            None => BTreeSet::new(),
        };
        let brought: Vec<String> = wanted
            .iter()
            .filter(|hash| after.contains(*hash) && !before.contains(*hash))
            .cloned()
            .collect();
        for hash in brought {
            wanted.remove(&hash);
            found.insert(hash);
        }
    }
    candidates
        .into_iter()
        .filter(|hash| found.contains(hash))
        .collect()
}

/// Whether a commit's `message` is the one the notes provider gives what
/// the person typed or made at `path` (`Edit <note>`, `Create <note>`):
/// a restore, an accepted proposal or wiki run, or a conflict copy saved
/// beside another note carries text the person did not write there.
#[cfg(feature = "history")]
pub(super) fn typed(message: &str, path: &str) -> bool {
    let line = message.lines().next().unwrap_or_default();
    let note = crate::stem(path);
    [format!("Edit {note}"), format!("Create {note}")]
        .iter()
        .any(|made| line == made)
}

/// Whether the person added (in the app) every copy, anywhere in the
/// note, of each of `source`'s lines: lines are told apart by their text
/// alone, so an agent's block made of lines the person also wrote
/// elsewhere is not taken for theirs.
#[cfg(feature = "history")]
fn all_yours(lines: &BTreeMap<String, Vec<Option<crate::ChangedBy>>>, source: &str) -> bool {
    let mut any = false;
    source
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .all(|line| {
            any = true;
            lines.get(line).is_some_and(|owners| {
                !owners.is_empty()
                    && owners.iter().all(|by| {
                        by.as_ref()
                            .is_some_and(|by| by.actor == Some(crate::Actor::You))
                    })
            })
        })
        && any
}

/// A SHA-256 in lowercase hex, as `ui.luau` gives it.
fn is_hash(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// `value` as a hash, for messages.
pub(in crate::provider) fn hash_of(value: &Value) -> Option<&str> {
    value.as_str().filter(|hash| is_hash(hash))
}
