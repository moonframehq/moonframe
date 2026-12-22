//! Which live blocks run without asking: those the person wrote, by the
//! vault's history (every line of the fence added by `you`, in the app),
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
        // Kept by the text alone: the person's saves commit as they write,
        // and what is committed later (an outside edit swept in) is never
        // theirs, so the answer for a text does not change.
        let stamp = crate::digest(text);
        if let Some((kept, hashes)) = self.written.get(path)
            && *kept == stamp
        {
            return hashes.clone();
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
