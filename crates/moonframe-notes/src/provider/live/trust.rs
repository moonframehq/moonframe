//! Which live blocks run without asking: the app's own stock blocks;
//! those the person ran once; and those the person typed: a block their
//! editor's save added (in the text it sent, not in the text it started
//! from), every line of which the vault's history also gives to `you`,
//! with the note on disk as history holds it. Run and typed blocks are
//! kept by their source's hash in the app's cache folder, never in the
//! note (VAULT.md 1). A block an agent wrote, or that came by import,
//! sync, an outside editor, a merge, a proposal or a restore, shows as
//! code with Run until then.

#[cfg(feature = "history")]
use crate::{Actor, ChangedBy};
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
/// Hashes kept in each list; past it the oldest go.
const MAX_KEPT: usize = 4096;
/// Notes whose authorship is remembered between refreshes.
const MAX_CACHED: usize = 64;
/// The file approvals are kept in, beside the index.
const FILE: &str = "live-approved.json";
/// The file the blocks the person typed are kept in, beside the index.
const TYPED_FILE: &str = "live-typed.json";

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

/// Block hashes kept in a file of the app's, oldest first.
#[derive(Default)]
struct Kept {
    file: Option<PathBuf>,
    hashes: Vec<String>,
}

impl Kept {
    fn open(file: PathBuf) -> Self {
        let hashes = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|hash| is_hash(hash))
            .collect();
        Self {
            file: Some(file),
            hashes,
        }
    }

    fn contains(&self, hash: &str) -> bool {
        self.hashes.iter().any(|kept| kept == hash)
    }

    /// Keeps `new` (hashes), writing the file once; whether any was new.
    fn add(&mut self, new: impl IntoIterator<Item = String>) -> Result<bool, Error> {
        let mut added = false;
        for hash in new {
            if !self.contains(&hash) {
                self.hashes.push(hash);
                added = true;
            }
        }
        if !added {
            return Ok(false);
        }
        if self.hashes.len() > MAX_KEPT {
            let over = self.hashes.len() - MAX_KEPT;
            self.hashes.drain(..over);
        }
        if let Some(file) = &self.file {
            let text = serde_json::to_string(&self.hashes)
                .map_err(|problem| Error::Invalid(problem.to_string()))?;
            crate::write::atomic_write(file, text.as_bytes())?;
        }
        Ok(true)
    }
}

/// The hashes of `text`'s live blocks.
fn hashes(text: &str) -> BTreeSet<String> {
    if !text.contains(FENCE) {
        return BTreeSet::new();
    }
    fences(text)
        .iter()
        .map(|source| moonframe_core::source_hash(source))
        .collect()
}

/// What decides whether a block runs, for one vault.
#[derive(Default)]
pub(in crate::provider) struct Trust {
    /// Hashes the person ran once.
    approved: Kept,
    /// Hashes of blocks the person's editor added in a save.
    typed: Kept,
    /// The hashes of a note's typed fences history gives the person, by
    /// note, for its text's digest.
    written: HashMap<String, (String, Vec<String>)>,
}

impl Trust {
    /// The lists kept beside `index` (the vault's index file).
    pub(in crate::provider) fn open(index: &Path) -> Self {
        Self {
            approved: Kept::open(index.with_file_name(FILE)),
            typed: Kept::open(index.with_file_name(TYPED_FILE)),
            written: HashMap::new(),
        }
    }

    /// The person ran the block with `hash`: it runs from now on.
    pub(in crate::provider) fn approve(&mut self, hash: &str) -> Result<bool, Error> {
        if !is_hash(hash) {
            return Err(Error::Invalid("not a block's hash".to_string()));
        }
        self.approved.add([hash.to_string()])
    }

    /// The person's editor saved `text`, having started from `base`: the
    /// blocks in it and not in `base` are theirs. Whether any was new.
    pub(in crate::provider) fn typed(&mut self, text: &str, base: &str) -> Result<bool, Error> {
        let before = hashes(base);
        let added = hashes(text)
            .into_iter()
            .filter(|hash| !before.contains(hash));
        let added = self.typed.add(added)?;
        if added {
            self.written.clear();
        }
        Ok(added)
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
                stock().contains(hash) || written.contains(hash) || self.approved.contains(hash)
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
        // Only blocks the person's editor added are theirs to begin with.
        let sources: Vec<&String> = sources
            .iter()
            .filter(|source| self.typed.contains(&moonframe_core::source_hash(source)))
            .collect();
        if sources.is_empty() {
            return Vec::new();
        }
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
            Ok(authorship) => sources
                .iter()
                .filter(|source| all_yours(&authorship.lines, source))
                .map(|source| moonframe_core::source_hash(source))
                .collect(),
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

/// Whether the person added (in the app) every copy, anywhere in the
/// note, of each of `source`'s lines: lines are told apart by their text
/// alone, so an agent's block made of lines the person also wrote
/// elsewhere is not taken for theirs.
#[cfg(feature = "history")]
fn all_yours(lines: &BTreeMap<String, Vec<Option<ChangedBy>>>, source: &str) -> bool {
    let mut code = source
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .peekable();
    code.peek().is_some()
        && code.all(|line| lines.get(line).is_some_and(|owners| only_yours(owners)))
}

/// Whether a line has copies, every one added by the person.
#[cfg(feature = "history")]
fn only_yours(owners: &[Option<ChangedBy>]) -> bool {
    let by_you =
        |by: &Option<ChangedBy>| by.as_ref().is_some_and(|by| by.actor == Some(Actor::You));
    !owners.is_empty() && owners.iter().all(by_you)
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
