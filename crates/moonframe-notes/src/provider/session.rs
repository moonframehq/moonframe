//! Concurrent vault session for the `notes` provider.
//!
//! Owns the dedicated [`IndexWriter`] (sole read-write SQLite connection),
//! a read-only [`Index`] for live view queries and summary counts, a
//! [`BackgroundScanner`] for scans and watcher refreshes on `write_low`, and a
//! [`SearchWorker`] for latest-query-wins live FTS5 search.
//!
//! Drop order is explicit: stop background scanner and search worker first,
//! drop the read-only [`Index`], then shut down [`IndexWriter`] with a
//! bounded zero-wait `wal_checkpoint(TRUNCATE)` so no reader blocks clean WAL
//! truncation and app quit never hangs.

use {
    super::{
        background::{BackgroundEvent, BackgroundScanner},
        search::{SearchWorker, ViewKey},
    },
    crate::{
        Error, Index, IndexWriter, IngestedSource, Renamed, Saved, SectionRenamed,
        StoredAttachment, attachments, create_note_file, ops, parse, prepare_vault_root, read_note,
        rename, scan, trash_note_file, vault_file,
        write::{self, Journal},
    },
    moonframe_providers::{Handle, Origin},
    serde_json::Value,
    std::{
        collections::BTreeSet,
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    },
};

#[cfg(feature = "history")]
use {
    super::wiki::run_lock::{Claim, Going, RunLock},
    crate::stem,
};

/// Bounded wait for worker and writer shutdown when closing a vault.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(250);
const WRITER_SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(500);

pub(super) struct VaultSession {
    root: PathBuf,
    journal: Journal,
    links_ready: Arc<AtomicBool>,
    scanner: Option<BackgroundScanner>,
    search: Option<SearchWorker>,
    reader: Option<Index>,
    writer: Option<IndexWriter>,
    #[cfg(feature = "history")]
    history: Option<crate::History>,
    /// Who the change being made is for: a person's editor, or an agent
    /// (see [`VaultSession::acting_as`]).
    #[cfg(feature = "history")]
    actor: std::cell::Cell<crate::Actor>,
    /// Commits that failed after their files were written, made before
    /// anything else is recorded, so an agent's text on disk is never taken
    /// for an edit made elsewhere and credited to a person.
    #[cfg(feature = "history")]
    unrecorded: std::sync::Mutex<Vec<Unrecorded>>,
    /// While a wiki run writes, here or in another app, what it may write is
    /// left for it to commit.
    #[cfg(feature = "history")]
    run_lock: RunLock,
}

impl VaultSession {
    pub(super) fn open(root: &Path, index_file: &Path) -> Result<Self, Error> {
        let (root, journal) = prepare_vault_root(root, index_file)?;
        // Opens/initializes the SQLite schema synchronously before spawning
        // read-only connections so `open_read_only` always sees `SCHEMA`.
        let writer = IndexWriter::start(index_file)?;
        let reader = Index::open_read_only(index_file)?;
        // Renames wait until the initial scan finishes resolving links.
        let links_ready = Arc::new(AtomicBool::new(false));
        let scanner = BackgroundScanner::start(
            root.clone(),
            index_file.to_path_buf(),
            writer.handle(),
            Arc::clone(&links_ready),
        )?;
        let search = SearchWorker::start(index_file)?;
        #[cfg(feature = "history")]
        let history = Some(crate::History::open_or_init(&root, Some(index_file))?);
        #[cfg(feature = "history")]
        let run_lock = RunLock::new(&root);
        Ok(Self {
            root,
            journal,
            links_ready,
            scanner: Some(scanner),
            search: Some(search),
            reader: Some(reader),
            writer: Some(writer),
            #[cfg(feature = "history")]
            history,
            #[cfg(feature = "history")]
            actor: std::cell::Cell::new(crate::Actor::You),
            #[cfg(feature = "history")]
            unrecorded: std::sync::Mutex::default(),
            #[cfg(feature = "history")]
            run_lock,
        })
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn reader(&self) -> Option<&Index> {
        self.reader.as_ref()
    }

    #[cfg(feature = "history")]
    pub(super) fn history(&self) -> Option<&crate::History> {
        self.history.as_ref()
    }

    pub(super) fn read(&self, path: &str) -> Result<String, Error> {
        read_note(&self.root, path)
    }

    /// Runs `f` with its changes made for an agent when `automated`: they
    /// are committed as [`crate::Actor::Assistant`]'s, and refused where they
    /// would rewrite what a person wrote (see [`crate::Locks::check_edit`]).
    pub(super) fn acting_as<T>(&mut self, automated: bool, f: impl FnOnce(&mut Self) -> T) -> T {
        #[cfg(feature = "history")]
        {
            let actor = if automated {
                crate::Actor::Assistant
            } else {
                crate::Actor::You
            };
            let previous = self.actor.replace(actor);
            let out = f(self);
            self.actor.set(previous);
            out
        }
        #[cfg(not(feature = "history"))]
        {
            let _ = automated;
            f(self)
        }
    }

    #[cfg(feature = "history")]
    pub(super) fn actor(&self) -> crate::Actor {
        self.actor.get()
    }

    /// Refuses an agent's change of `path` to `after` that would rewrite
    /// what a person wrote; a person's own change always passes.
    fn guard(&self, path: &str, after: &str, base: Option<&str>) -> Result<(), Error> {
        #[cfg(feature = "history")]
        self.not_held(path)?;
        #[cfg(feature = "history")]
        if !self.actor().is_human() {
            let Some((before, locks)) = self.judged(path)? else {
                return Ok(());
            };
            // Judged as it would be saved: merged with what changed since `base`.
            let merged = base
                .filter(|base| *base != before)
                .and_then(|base| write::merge(base, after, &before));
            let after = merged.as_deref().unwrap_or(after);
            return locks.check_edit(path, &before, after);
        }
        let _ = (path, after, base);
        Ok(())
    }

    /// Refuses a save of `path` while a wiki run writes it: the save would
    /// commit the agent's unfinished text as the saver's, out of the run's
    /// review.
    #[cfg(feature = "history")]
    fn not_held(&self, path: &str) -> Result<(), Error> {
        // Not `Locked`: an editor's save waits and is tried again once the
        // run ends, rather than dropped as refused.
        if crate::wiki::agent_writes(path) && self.wiki_held() {
            return Err(Error::Invalid(format!(
                "a wiki run is writing {path}; save it once the run ends"
            )));
        }
        Ok(())
    }

    /// Refuses a rename while a wiki run writes: it rewrites links in any
    /// note, the run's pages among them.
    #[cfg(feature = "history")]
    fn not_renaming(&self) -> Result<(), Error> {
        if self.wiki_held() {
            return Err(Error::Invalid(
                "a wiki run is going; rename once it ends".to_string(),
            ));
        }
        Ok(())
    }

    /// For an agent's change: `path`'s text on disk and the locks history
    /// gives it, or `None` when there is no such note. Edits made elsewhere
    /// are recorded first, as the person's. A note history does not hold as
    /// it is on disk (another spelling of a tracked one, one kept out of
    /// history, one too large to record) cannot be judged, so is refused
    /// rather than taken as nobody's.
    #[cfg(feature = "history")]
    fn judged(&self, path: &str) -> Result<Option<(String, crate::Locks)>, Error> {
        let Some(history) = &self.history else {
            return Ok(None);
        };
        self.absorb_external()?;
        let before = match self.read(path) {
            Ok(text) => text,
            Err(Error::NotFound(_)) => return Ok(None),
            Err(error) => return Err(error),
        };
        let recorded = match history.head_oid()? {
            Some(head) if !history.log_path(path, 1, None)?.is_empty() => {
                history.read(&head, path)?
            },
            _ => None,
        };
        if recorded.as_deref() != Some(before.as_str()) {
            return Err(Error::Locked(format!(
                "{path} is not in history as it is on disk, so cannot be judged"
            )));
        }
        Ok(Some((before, history.locks(path)?)))
    }

    /// For an agent's rename: refused while other notes link to `path`, since
    /// renaming rewrites those links, in text that may be a person's.
    #[cfg(feature = "history")]
    fn unlinked(&self, path: &str) -> Result<(), Error> {
        let index = self
            .reader
            .as_ref()
            .ok_or_else(|| Error::Invalid("vault session closed".to_string()))?;
        if index.backlinks(path, 0, 1)?.is_empty() {
            Ok(())
        } else {
            Err(Error::Locked(format!(
                "other notes link to {path}; renaming would rewrite them"
            )))
        }
    }

    /// Saves `text` to disk (journaled + merged) without touching the index
    /// yet, returning the [`Saved`] outcome and the dirty paths to refresh.
    pub(super) fn write_file_only(
        &self,
        path: &str,
        text: &str,
        base: Option<&str>,
        stamp: &str,
    ) -> Result<(Saved, Vec<String>), Error> {
        vault_file(&self.root, path)?;
        self.guard(path, text, base)?;
        #[cfg(feature = "history")]
        self.sweep(path)?;
        let saved = write::save(&self.root, &self.journal, path, text, base, stamp)?;
        let mut dirty = vec![path.to_string()];
        if let Saved::Conflict { copy, .. } = &saved {
            dirty.push(copy.clone());
        }
        #[cfg(feature = "history")]
        if !matches!(saved, Saved::Unchanged { .. })
            && let Some(history) = &self.history
        {
            let touched: Vec<&str> = dirty.iter().map(String::as_str).collect();
            let message = format!("Edit {}", stem(path));
            self.record(history, &touched, self.actor(), &message)?;
        }
        Ok((saved, dirty))
    }

    /// Saves `text` to disk (journaled + merged) and refreshes the index on
    /// the strict `write_high` lane.
    pub(super) fn write(
        &self,
        path: &str,
        text: &str,
        base: Option<&str>,
        stamp: &str,
    ) -> Result<Saved, Error> {
        let (saved, dirty) = self.write_file_only(path, text, base, stamp)?;
        self.refresh_paths_high("save_refresh", &dirty)?;
        Ok(saved)
    }

    #[cfg(feature = "history")]
    pub(super) fn write_as(
        &self,
        path: &str,
        text: &str,
        base: Option<&str>,
        stamp: &str,
        actor: crate::Actor,
        message: &str,
    ) -> Result<Saved, Error> {
        vault_file(&self.root, path)?;
        self.not_held(path)?;
        self.sweep(path)?;
        let saved = write::save(&self.root, &self.journal, path, text, base, stamp)?;
        let mut dirty = vec![path.to_string()];
        if let Saved::Conflict { copy, .. } = &saved {
            dirty.push(copy.clone());
        }
        self.refresh_paths_high("save_refresh", &dirty)?;
        if !matches!(saved, Saved::Unchanged { .. })
            && let Some(history) = &self.history
        {
            let touched: Vec<&str> = dirty.iter().map(String::as_str).collect();
            self.record(history, &touched, actor, message)?;
        }
        Ok(saved)
    }

    /// Creates a new note on disk and indexes it on `write_high`.
    pub(super) fn create(&self, path: &str, text: &str) -> Result<String, Error> {
        #[cfg(feature = "history")]
        {
            self.create_as(path, text, self.actor())
        }
        #[cfg(not(feature = "history"))]
        {
            let written = create_note_file(&self.root, &self.journal, path, text)?;
            self.refresh_paths_high("create_refresh", &[path.to_string()])?;
            Ok(written)
        }
    }

    #[cfg(feature = "history")]
    pub(super) fn create_as(
        &self,
        path: &str,
        text: &str,
        actor: crate::Actor,
    ) -> Result<String, Error> {
        self.not_held(path)?;
        let written = create_note_file(&self.root, &self.journal, path, text)?;
        self.refresh_paths_high("create_refresh", &[path.to_string()])?;
        if let Some(history) = &self.history {
            let message = format!("Create {}", stem(path));
            self.record(history, &[path], actor, &message)?;
        }
        Ok(written)
    }

    /// Moves a note to `.commonplace/trash/` and updates the index on
    /// `write_high`.
    pub(super) fn trash(&self, path: &str) -> Result<(), Error> {
        self.guard(path, "", None)?;
        trash_note_file(&self.root, path)?;
        self.refresh_paths_high("trash_refresh", &[path.to_string()])?;
        #[cfg(feature = "history")]
        if let Some(history) = &self.history {
            let message = format!("Delete {}", stem(path));
            self.record(history, &[path], self.actor(), &message)?;
        }
        Ok(())
    }

    /// Renames a note and rewrites links atomically on the `write_high` lane,
    /// requiring a complete link graph and preventing concurrent background
    /// writes from interleaving with the rename's index reads or updates.
    pub(super) fn rename(&self, from: &str, to: &str) -> Result<Renamed, Error> {
        // An agent moves only notes it wrote all of; links to the note are
        // rewritten in a commit marked as a move, so no one's text changes hands.
        #[cfg(feature = "history")]
        self.not_renaming()?;
        #[cfg(feature = "history")]
        if !self.actor().is_human() {
            vault_file(&self.root, from)?;
            let held = self.judged(from)?.is_some_and(|(_, locks)| locks.any());
            if held {
                return Err(Error::Locked(format!("{from} holds a person's writing")));
            }
            self.unlinked(from)?;
        }
        let writer = self
            .writer
            .as_ref()
            .ok_or_else(|| Error::Invalid("vault session closed".to_string()))?;
        let root = self.root.clone();
        let journal = self.journal.clone();
        let links_ready = Arc::clone(&self.links_ready);
        let from = from.to_string();
        let to = to.to_string();
        let (renamed, dirty) = writer.handle().write_high_labeled("rename", move |index| {
            if !links_ready.load(Ordering::Acquire) {
                return Err(Error::Invalid(
                    "vault is still indexing; try renaming once indexing finishes".to_string(),
                ));
            }
            let (renamed, dirty) = rename::rename_files(&root, &journal, index, &from, &to)?;
            let (changed, removed) = scan::prepare_refresh_batch(&root, &dirty);
            index.apply(&changed, &removed, &[])?;
            Ok((renamed, dirty))
        })?;
        #[cfg(feature = "history")]
        if let Some(history) = &self.history {
            let touched: Vec<&str> = dirty.iter().map(String::as_str).collect();
            let message = crate::history::move_message(&renamed.from, &renamed.to);
            self.record(history, &touched, self.actor(), &message)?;
        }
        #[cfg(not(feature = "history"))]
        let _ = dirty;
        Ok(renamed)
    }

    pub(super) fn link(
        &self,
        path: &str,
        property: &str,
        target: &str,
        stamp: &str,
    ) -> Result<Saved, Error> {
        let current = self.read(path)?;
        let updated = parse::add_link_entry(&current, property, target)?;
        self.write(path, &updated, Some(&current), stamp)
    }

    pub(super) fn unlink(
        &self,
        path: &str,
        property: &str,
        target: &str,
        stamp: &str,
    ) -> Result<Saved, Error> {
        let current = self.read(path)?;
        let updated = parse::remove_link_entry(&current, property, target)?;
        self.write(path, &updated, Some(&current), stamp)
    }

    pub(super) fn set_property(
        &self,
        path: &str,
        key: &str,
        value: &Value,
        stamp: &str,
    ) -> Result<Saved, Error> {
        let current = self.read(path)?;
        let updated = parse::set_property(&current, key, value)?;
        self.write(path, &updated, Some(&current), stamp)
    }

    pub(super) fn remove_property(
        &self,
        path: &str,
        key: &str,
        stamp: &str,
    ) -> Result<Saved, Error> {
        let current = self.read(path)?;
        let updated = parse::remove_property(&current, key)?;
        self.write(path, &updated, Some(&current), stamp)
    }

    pub(super) fn link_mention(
        &self,
        src_path: &str,
        target_path: &str,
        stamp: &str,
    ) -> Result<Option<Saved>, Error> {
        let index = self
            .reader
            .as_ref()
            .ok_or_else(|| Error::Invalid("vault session closed".to_string()))?;
        let current = self.read(src_path)?;
        let Some(updated) = ops::link_mention_text(index, src_path, &current, target_path)? else {
            return Ok(None);
        };
        let saved = self.write(src_path, &updated, Some(&current), stamp)?;
        Ok(Some(saved))
    }

    pub(super) fn rename_section(
        &self,
        path: &str,
        old_heading: &str,
        new_heading: &str,
    ) -> Result<SectionRenamed, Error> {
        #[cfg(feature = "history")]
        self.not_renaming()?;
        #[cfg(feature = "history")]
        if !self.actor().is_human() {
            vault_file(&self.root, path)?;
            let judged = self.judged(path)?;
            let held = judged
                .as_ref()
                .is_some_and(|(_, locks)| locks.is_section_locked(old_heading));
            if held {
                return Err(Error::Locked(format!("section {old_heading:?} in {path}")));
            }
            // Links to the section inside the note itself would be rewritten
            // too, in lines that may be a person's.
            // Judged by the rewrite itself, run without writing: links it
            // would change here are exactly the ones renaming changes.
            let index = self
                .reader
                .as_ref()
                .ok_or_else(|| Error::Invalid("vault session closed".to_string()))?;
            let linked_within = match (judged, index.row_of(path)?) {
                (Some((text, _)), Some(row)) => {
                    let key = parse::section_key(old_heading);
                    ops::rewrite_heading_links(index, &text, path, row, &key, new_heading)?.1 > 0
                },
                _ => false,
            };
            if linked_within {
                return Err(Error::Locked(format!(
                    "{path} links to its section {old_heading:?}; renaming would rewrite them"
                )));
            }
            self.unlinked(path)?;
        }
        let writer = self
            .writer
            .as_ref()
            .ok_or_else(|| Error::Invalid("vault session closed".to_string()))?;
        let root = self.root.clone();
        let journal = self.journal.clone();
        let path_owned = path.to_string();
        let old_owned = old_heading.to_string();
        let new_owned = new_heading.to_string();
        let (result, dirty) =
            writer
                .handle()
                .write_high_labeled("rename_section", move |index| {
                    let (result, dirty) = ops::rename_section_files(
                        &root,
                        &journal,
                        index,
                        &path_owned,
                        &old_owned,
                        &new_owned,
                    )?;
                    let (changed, removed) = scan::prepare_refresh_batch(&root, &dirty);
                    index.apply(&changed, &removed, &[])?;
                    Ok((result, dirty))
                })?;
        #[cfg(feature = "history")]
        if let Some(history) = &self.history {
            let touched: Vec<&str> = dirty.iter().map(String::as_str).collect();
            let message =
                format!("Rename section \"{old_heading}\" to \"{new_heading}\" in {path}");
            self.record(history, &[path], self.actor(), &message)?;
            // Links elsewhere rewritten to the new heading: a move, which takes
            // no one's text from them.
            let others: Vec<&str> = touched.into_iter().filter(|other| *other != path).collect();
            if !others.is_empty() {
                let message =
                    crate::history::moved(&format!("Rewrite links to {} sections", stem(path)));
                self.record(history, &others, self.actor(), &message)?;
            }
        }
        #[cfg(not(feature = "history"))]
        let _ = dirty;
        Ok(result)
    }

    #[cfg(feature = "history")]
    pub(super) fn restore(
        &self,
        path: &str,
        oid: &str,
        actor: crate::Actor,
    ) -> Result<Saved, Error> {
        let Some(history) = &self.history else {
            return Err(Error::Invalid("vault history not initialized".to_string()));
        };
        // An old version may hold text a person has since removed: bringing
        // it back is theirs to do, never an agent's.
        if !actor.is_human() || !self.actor().is_human() {
            return Err(Error::Locked(format!(
                "only a person's editor may restore {path}"
            )));
        }
        let text = crate::read_at_oid(history, path, oid)?;
        self.guard(path, &text, None)?;
        let short = &oid[..oid.len().min(7)];
        let message = format!("Restore {} ({short})", stem(path));
        self.write_as(path, &text, None, "restore", actor, &message)
    }

    #[cfg(feature = "history")]
    pub(super) fn absorb_external(
        &self,
    ) -> Result<Option<(String, Vec<crate::ChangedPath>)>, Error> {
        let Some(history) = &self.history else {
            return Ok(None);
        };
        // Changes this app wrote and could not yet record go in first, as
        // theirs; until they do, nothing is absorbed as made elsewhere.
        self.record_waiting(history)?;
        let (holding, _claim) = self.no_run_begins();
        let held = |path: &str| holding && crate::wiki::agent_writes(path);
        let Some((oid, changes)) = history.absorb_external_except(&held)? else {
            return Ok(None);
        };
        let mut dirty: Vec<String> = changes
            .iter()
            .filter_map(|c| crate::briefing::indexed_path(&c.path))
            .collect();
        dirty.sort();
        dirty.dedup();
        if !dirty.is_empty() {
            self.refresh_paths_high("external_refresh", &dirty)?;
        }
        Ok(Some((oid, changes)))
    }

    /// Commits what is on disk at `path` and not in history yet (an outside
    /// edit the sweep has not taken in) as made elsewhere, before a save
    /// merges it: what a change merges in is never credited to its actor.
    #[cfg(feature = "history")]
    fn sweep(&self, path: &str) -> Result<(), Error> {
        let Some(history) = &self.history else {
            return Ok(());
        };
        self.record_waiting(history)?;
        // A wiki run's own writes under way are its to commit, as in the sweep.
        if !crate::wiki::agent_writes(path) {
            if self.root.join(path).is_file() {
                history.commit_paths(&[path], crate::Actor::External, "Edited outside Moonbase")?;
            }
            return Ok(());
        }
        let (held, _claim) = self.no_run_begins();
        if !held && self.root.join(path).is_file() {
            history.commit_paths(&[path], crate::Actor::External, "Edited outside Moonbase")?;
        }
        Ok(())
    }

    /// Commits `paths` as `actor`'s; on failure (the write lock held by
    /// another app, say) keeps the commit to make again before anything
    /// else is recorded.
    #[cfg(feature = "history")]
    fn record(
        &self,
        history: &crate::History,
        paths: &[&str],
        actor: crate::Actor,
        message: &str,
    ) -> Result<(), Error> {
        self.record_waiting(history)?;
        // The files as this change left them, taken before trying to commit
        // (not after a failure, when someone else may have changed them).
        let files: Vec<(String, Option<Vec<u8>>)> = paths
            .iter()
            .map(|path| (path.to_string(), std::fs::read(self.root.join(path)).ok()))
            .collect();
        if let Err(error) = history.commit_paths(paths, actor, message) {
            self.unrecorded
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(Unrecorded {
                    files,
                    actor,
                    message: message.to_string(),
                });
            return Err(error);
        }
        Ok(())
    }

    /// Writes `text` to `path` through the journal, merged with what changed
    /// since `base`, without committing it: a wiki run commits its files
    /// together ([`VaultSession::commit_run`]).
    #[cfg(feature = "history")]
    pub(super) fn write_unrecorded(
        &self,
        path: &str,
        text: &str,
        base: Option<&str>,
    ) -> Result<Saved, Error> {
        let file = vault_file(&self.root, path)?;
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        write::save(
            &self.root,
            &self.journal,
            path,
            text,
            base,
            &super::actions::stamp(),
        )
    }

    /// Holds what a wiki run may write out of the external sweep while it
    /// runs (`true`), or lets it go. Called with the run lock claimed.
    #[cfg(feature = "history")]
    pub(super) fn hold_wiki(&self, held: bool) {
        self.run_lock.run(held);
    }

    /// Whether a wiki run is writing, or was cut short and is still to be
    /// salvaged, in this app or another.
    #[cfg(feature = "history")]
    pub(super) fn wiki_held(&self) -> bool {
        self.run_lock.going() != Going::No
    }

    /// Whether a wiki run is writing and, when none is, a claim that keeps
    /// any app from beginning one: held through a scan and its commit, so a
    /// run's first pages are never taken for the person's.
    #[cfg(feature = "history")]
    fn no_run_begins(&self) -> (bool, Option<Claim>) {
        if self.wiki_held() {
            return (true, None);
        }
        let claim = self.run_lock.claim().ok();
        // Refused: one began meanwhile, or the vault takes no lock at all.
        (claim.is_none() && self.wiki_held(), claim)
    }

    #[cfg(feature = "history")]
    pub(super) fn run_lock(&self) -> &RunLock {
        &self.run_lock
    }

    /// Commits `paths` as one change of `actor`'s (a wiki run), after any
    /// waiting commits, and indexes them again; the new commit, if any.
    #[cfg(feature = "history")]
    pub(super) fn commit_run(
        &self,
        paths: &[&str],
        actor: crate::Actor,
        message: &str,
    ) -> Result<Option<String>, Error> {
        let history = self
            .history
            .as_ref()
            .ok_or_else(|| Error::Invalid("vault history not initialized".to_string()))?;
        self.record_waiting(history)?;
        let oid = history.commit_paths(paths, actor, message)?;
        let mut notes: Vec<String> = paths
            .iter()
            .filter_map(|path| crate::briefing::indexed_path(path))
            .collect();
        notes.sort();
        notes.dedup();
        // The commit is made: a failed refresh must not hide it from the
        // run that records it. The watcher indexes the paths later.
        if !notes.is_empty()
            && let Err(error) = self.refresh_paths_high("wiki_refresh", &notes)
        {
            tracing::warn!(%error, "indexing a wiki run's pages failed");
        }
        Ok(oid)
    }

    /// Commits the notes an import wrote as [`crate::Actor::Import`]'s, each
    /// only while it still holds the text the import wrote: one changed since
    /// (a person editing it mid-import) is left for the external sweep, so
    /// their writing stays theirs.
    #[cfg(feature = "history")]
    pub(super) fn record_import(&self, written: &[(String, String)]) -> Result<(), Error> {
        let Some(history) = &self.history else {
            return Ok(());
        };
        let paths: Vec<&str> = written
            .iter()
            .filter(|(path, digest)| {
                std::fs::read(self.root.join(path))
                    .is_ok_and(|bytes| crate::text::digest_bytes(&bytes) == *digest)
            })
            .map(|(path, _)| path.as_str())
            .collect();
        if paths.is_empty() {
            return Ok(());
        }
        let notes = if paths.len() == 1 {
            "note"
        } else {
            "notes"
        };
        let message = format!("Import {} {notes}", paths.len());
        self.record(history, &paths, crate::Actor::Import, &message)
    }

    /// Makes the commits that failed before, oldest first.
    #[cfg(feature = "history")]
    fn record_waiting(&self, history: &crate::History) -> Result<(), Error> {
        let mut waiting = self
            .unrecorded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while let Some(next) = waiting.first() {
            // Changed again since (a person's edit, say): no longer only this
            // actor's, so not credited to it; absorbed as made elsewhere.
            let unchanged = next
                .files
                .iter()
                .all(|(path, bytes)| std::fs::read(self.root.join(path)).ok() == *bytes);
            if unchanged {
                let paths: Vec<&str> = next.files.iter().map(|(path, _)| path.as_str()).collect();
                history.commit_paths(&paths, next.actor, &next.message)?;
            }
            waiting.remove(0);
        }
        Ok(())
    }

    #[cfg(feature = "history")]
    pub(super) fn sync_journal_day(&self, date: &str) -> Result<bool, Error> {
        let Some(history) = &self.history else {
            return Ok(false);
        };
        let day_path = format!("journal/{date}.md");
        let current = match self.read(&day_path) {
            Ok(text) => text,
            Err(Error::NotFound(_)) => String::new(),
            Err(error) => return Err(error),
        };
        let Some(updated) = crate::journal::build_journal_sync(history, &day_path, &current, date)?
        else {
            return Ok(false);
        };
        // The journal is automation too: it may not take out or rewrite what
        // a person wrote there (a bullet they typed back by hand, say).
        if !current.is_empty() {
            let allowed = match self.judged(&day_path) {
                Ok(Some((before, locks))) => locks.check_edit(&day_path, &before, &updated).is_ok(),
                Ok(None) => true,
                Err(_) => false,
            };
            if !allowed {
                return Ok(false);
            }
        }
        let message = format!("Journal for {date}");
        self.write_as(
            &day_path,
            &updated,
            (!current.is_empty()).then_some(current.as_str()),
            date,
            crate::Actor::Seed,
            &message,
        )?;
        Ok(true)
    }

    pub(super) fn store_attachment(
        &self,
        bytes: &[u8],
        original_name: &str,
        year_month: Option<(i32, u32)>,
    ) -> Result<StoredAttachment, Error> {
        attachments::store_attachment_at(&self.root, bytes, original_name, year_month)
    }

    pub(super) fn ingest_binary(
        &self,
        bytes: &[u8],
        original_name: &str,
        title: Option<&str>,
        mime: Option<&str>,
        extracted_text: Option<&str>,
        date: &str,
    ) -> Result<IngestedSource, Error> {
        let (stored, source_path, body) = attachments::prepare_ingest_source(
            &self.root,
            bytes,
            original_name,
            title,
            mime,
            extracted_text,
            date,
        )?;
        #[cfg(feature = "history")]
        self.create_as(&source_path, &body, crate::Actor::Capture)?;
        #[cfg(not(feature = "history"))]
        self.create(&source_path, &body)?;
        Ok(IngestedSource {
            source_path,
            attachment: stored,
        })
    }

    /// Refreshes one path on `write_high` (used by tests and interactive ops).
    #[cfg(test)]
    pub(super) fn refresh_high(&self, path: &str) -> Result<(), Error> {
        self.refresh_paths_high("test_refresh", &[path.to_string()])
    }

    pub(super) fn refresh_paths_high(
        &self,
        label: &'static str,
        paths: &[String],
    ) -> Result<(), Error> {
        let writer = self
            .writer
            .as_ref()
            .ok_or_else(|| Error::Invalid("vault session closed".to_string()))?;
        let (changed, removed) = scan::prepare_refresh_batch(&self.root, paths);
        writer
            .handle()
            .write_high_labeled(label, move |index| index.apply(&changed, &removed, &[]))
    }

    pub(super) fn request_scan(&self, initial: bool) {
        if let Some(scanner) = &self.scanner {
            scanner.request_scan(initial);
        }
    }

    pub(super) fn request_refresh(&self, paths: BTreeSet<String>) {
        if let Some(scanner) = &self.scanner {
            scanner.request_refresh(paths);
        }
    }

    pub(super) fn drain_background(&self) -> Vec<BackgroundEvent> {
        self.scanner
            .as_ref()
            .map(BackgroundScanner::drain_events)
            .unwrap_or_default()
    }

    pub(super) fn submit_search(
        &self,
        owner: String,
        view_id: String,
        query: &Value,
        host: Handle,
        origin: Origin,
        force_send: bool,
    ) {
        if let Some(search) = &self.search {
            search.submit(owner, view_id, query, host, origin, force_send);
        }
    }

    pub(super) fn cancel_search(&self, key: &ViewKey) {
        if let Some(search) = &self.search {
            search.cancel(key);
        }
    }
}

impl Drop for VaultSession {
    fn drop(&mut self) {
        // Stop background readers with bounded waits before shutting down the
        // writer so switching vaults or quitting never blocks on slow I/O and
        // no lingering read transaction blocks `wal_checkpoint(TRUNCATE)`.
        if let Some(mut scanner) = self.scanner.take() {
            scanner.stop_fast(SHUTDOWN_TIMEOUT);
        }
        if let Some(mut search) = self.search.take() {
            search.stop_fast(SHUTDOWN_TIMEOUT);
        }
        self.reader = None;
        if let Some(mut writer) = self.writer.take() {
            writer.shutdown_fast(WRITER_SHUTDOWN_TIMEOUT);
        }
    }
}

/// A commit that failed after its files were written: each file as written
/// (`None`: removed), who wrote it, and the message.
#[cfg(feature = "history")]
struct Unrecorded {
    files: Vec<(String, Option<Vec<u8>>)>,
    actor: crate::Actor,
    message: String,
}
