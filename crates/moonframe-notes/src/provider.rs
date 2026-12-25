//! The `notes` native provider: a Commonplace vault for the app's mods,
//! shared as `app.notes`.
//!
//! Publishes a small summary: `{ available, reason?, missing?, vault = { path,
//! name }, status ("indexing" "ready"), counts = { all, notes, wiki, briefings, raw,
//! journal }, tags, today, today_path, import?, enhancing, version }`
//! (`enhancing`: the notes being enhanced). `version` goes
//! up each time the index changes.
//!
//! What a mod shows it asks for as a live query (see `views`):
//! `{ watch = { id, kind, ... } }` is answered `{ view = id, data }` now and
//! again whenever the answer changes; `{ unwatch = id }` stops it. Any mod may
//! watch, unless `[settings] readers` names those that may.
//!
//! Changes, only from the mods in `[settings] writers`. Those also in
//! `[settings] editors` are a person's; every other writer is an agent, whose
//! changes are committed as the assistant's and refused where they would
//! rewrite what a person wrote. Each answered
//! `{ reply = id, action, ok, ... | error }` (see `actions`):
//! `save = { path, text, base? }` (written once typing stops, merged with
//! changes made elsewhere since `base`, the text the edit changed, else
//! since the text this editor last had; a write that fails is answered
//! `ok = false, kept = true` and tried again, and edits still waiting are
//! written when the provider stops; see `save`),
//! `create = { path, text? }`, `rename = { from, to }`, `trash = path`,
//! `capture = { text, to? = "inbox" | "today" }`, `inbox = { op = "keep" |
//! "task" | "note" | "drop", line }`, `today = true`, `import = { source =
//! "apple-notes", export?, into?, dry_run? }` (`export`: the folder of
//! Notes.app's Markdown export, joined with what Notes.app says), `enhance
//! = { path }` (titles for bare web links, favicons for their hosts; see
//! `enhance`), `open_vault = path`.
//!
//! The vault is `[settings] vault` (`~` allowed), else the one last opened
//! with `open_vault` in any app, else `~/Commonplace`, made with a starting
//! layout the first time. When the one last opened is not there, `available`
//! is false and `missing` its path, until it is back (see `folder`). Its index is in the cache folder, or at `[settings] index`.

// keep-sorted start
mod actions;
mod background;
mod enhance;
mod folder;
mod live;
mod quota;
mod save;
mod search;
mod session;
#[cfg(test)]
mod tests;
mod views;
mod watch;
#[cfg(feature = "history")]
mod wiki;
// keep-sorted end

use {
    background::BackgroundEvent,
    folder::expand,
    moonframe_core::Data,
    moonframe_providers::{Handle, Native, Origin, to_json},
    save::Pending,
    serde_json::{Value, json},
    session::VaultSession,
    std::{
        collections::{BTreeMap, BTreeSet, HashMap},
        path::PathBuf,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    },
    views::View,
    watch::Watch,
};

#[cfg(feature = "history")]
use wiki::run_lock::Going;

/// How long the pages of a run whose app quit must be left alone before it is
/// salvaged.
#[cfg(feature = "history")]
const CUT_SHORT_QUIET: Duration = Duration::from_millis(if cfg!(test) {
    500
} else {
    10_000
});

/// How long without a keystroke before an edit is written.
const QUIET: Duration = Duration::from_millis(500);

/// How long after external edits stop before committing them as `External`.
#[cfg(feature = "history")]
const EXTERNAL_QUIET: Duration = Duration::from_secs(2);

/// How long after vault changes stop before refreshing today's `## Changes` in the journal.
#[cfg(feature = "history")]
const JOURNAL_QUIET: Duration = Duration::from_secs(3);

/// A whole scan now and then, in case the watcher missed something.
const RESCAN: Duration = Duration::from_secs(300);

pub fn native() -> Box<dyn Native> {
    Box::new(Provider::default())
}

/// An import running on a thread of its own.
#[derive(Clone, Debug, Default)]
pub(crate) struct ImportState {
    pub running: bool,
    pub phase: String,
    pub done: usize,
    pub total: usize,
    pub report: Option<Value>,
    pub error: Option<String>,
    pub owner: String,
    pub reply: Value,
    pub vault: Option<PathBuf>,
    pub finished: bool,
    /// Every note the import wrote with the digest of what it wrote, to
    /// commit as [`crate::Actor::Import`]'s.
    pub written: Vec<(String, String)>,
}

#[derive(Default)]
pub(crate) struct Provider {
    vault: Option<VaultSession>,
    watch: Option<Watch>,
    reason: Option<String>,
    /// The chosen vault, while its folder is not there.
    missing: Option<folder::Missing>,
    /// Where the choice is kept in tests, in place of the user's own file.
    #[cfg(test)]
    memory: Option<PathBuf>,
    indexing: bool,
    scan_pending: bool,
    scan_in_flight: bool,
    /// Bumped each time the index changes.
    version: u64,
    views: BTreeMap<(String, String), View>,
    /// `[settings] editors`, read when the provider starts.
    editors: BTreeSet<String>,
    /// The mods that may read the notes; any when the settings name none.
    readers: Option<BTreeSet<String>>,
    /// Edits waiting to be written, by editor and note.
    pending: BTreeMap<save::Key, Pending>,
    /// The hash of what this provider last wrote to each note and the
    /// editor it wrote for, so that write coming back from the watcher is
    /// not sent to that editor (which would undo keystrokes made since);
    /// every other editor showing the note gets the new text.
    written: HashMap<String, (String, String)>,
    /// The text each editor was last known to have of each note, by
    /// editor and note: the base its next edit is merged from when it
    /// sends none.
    known: HashMap<save::Key, String>,
    /// The day views were last run for, so date-bound views (today's
    /// journal) move on at midnight.
    day: String,
    /// The day in tests, in place of the clock.
    #[cfg(test)]
    clock: Option<String>,
    import: Arc<Mutex<ImportState>>,
    enhance: Arc<Mutex<enhance::Enhancing>>,
    live: live::Live,
    last_import: Option<String>,
    scanned: Option<Instant>,
    published: Option<String>,
    #[cfg(feature = "history")]
    external_dirty: Option<Instant>,
    /// Since when nothing has written the pages of a run whose app quit.
    #[cfg(feature = "history")]
    cut_short: Option<Instant>,
    #[cfg(feature = "history")]
    journal_dirty: Option<Instant>,
}

impl Provider {
    fn writers(host: &Handle) -> Vec<String> {
        Self::mods_in(host, "writers")
    }

    /// Whether `from` is an agent: any writer not in `[settings] editors`,
    /// so a mod nobody said is a person's is held to the authorship locks.
    fn automated(&self, from: &str) -> bool {
        !self.editors.contains(from)
    }

    /// Whether `from`, or the mod that drew it, may read the vault's notes.
    fn may_read(&self, from: &str) -> bool {
        let owner = from.split('/').next().unwrap_or(from);
        (self.readers.as_ref()).is_none_or(|readers| readers.contains(owner))
    }

    fn mods_in(host: &Handle, setting: &str) -> Vec<String> {
        to_json(host.settings())
            .get(setting)
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Opens (and the first time, makes) the vault and starts watching it.
    fn open(&mut self, host: &Handle, root: PathBuf) {
        self.vault = None;
        self.missing = None;
        self.watch = None;
        self.views.values_mut().for_each(|view| view.sent = None);
        // Paths are the old vault's: none of it applies to another.
        self.pending.clear();
        self.written.clear();
        self.known.clear();
        if let Err(problem) = folder::prepare(&root) {
            self.reason = Some(format!("making {}: {problem}", root.display()));
            return;
        }
        let index = to_json(host.settings())
            .get("index")
            .and_then(Value::as_str)
            .map(expand);
        let canonical = root.canonicalize().unwrap_or_else(|_| root.clone());
        let index_file = index.unwrap_or_else(|| crate::default_index(&canonical));
        self.live.open(&index_file);
        let opened = VaultSession::open(&root, &index_file);
        match opened {
            #[cfg_attr(not(feature = "history"), allow(unused_mut))]
            Ok(mut vault) => {
                #[cfg(feature = "history")]
                wiki::recover(&mut vault);
                self.watch = Watch::start(vault.root()).ok();
                self.vault = Some(vault);
                self.reason = None;
                self.indexing = true;
                self.scan_pending = true;
                self.scan_in_flight = false;
                self.scanned = None;
            },
            Err(problem) => self.reason = Some(format!("opening {}: {problem}", root.display())),
        }
    }

    fn summary(&self) -> Value {
        let Some(vault) = &self.vault else {
            return json!({ "available": false, "missing": self.missing_path(), "reason": self.reason.clone().unwrap_or_else(|| "no vault".to_string()) });
        };
        let Some(index) = vault.reader() else {
            return json!({ "available": false, "reason": "no index" });
        };
        let count = |folder: &str| index.count(folder).unwrap_or(0);
        let today = self.today();
        let import = self
            .import
            .lock()
            .ok()
            .map(|state| state.clone())
            .unwrap_or_default();
        json!({
            "available": true,
            "vault": { "path": vault.root().display().to_string(), "name": vault.root().file_name().map(|name| name.to_string_lossy().into_owned()) },
            "status": if self.indexing { "indexing" } else { "ready" },
            "counts": { "all": count(""), "notes": count("notes"), "wiki": count("wiki"), "briefings": count("briefings"), "raw": count("raw"), "journal": count("journal"), "files": index.file_count().unwrap_or(0) },
            "types": index.types(false).unwrap_or_default().into_iter().take(24).collect::<Vec<_>>(),
            "tags": index.tags().unwrap_or_default().into_iter().take(40).collect::<Vec<_>>(),
            "today": today,
            "today_path": format!("journal/{today}.md"),
            "import": if import.running || import.report.is_some() || import.error.is_some() {
                json!({ "running": import.running, "phase": import.phase, "done": import.done, "total": import.total, "report": import.report, "error": import.error })
            } else { Value::Null },
            "enhancing": self.enhancing(),
            "version": self.version,
        })
    }

    fn publish(&mut self, host: &Handle) {
        let summary = self.summary();
        let line = summary.to_string();
        if self.published.as_ref() != Some(&line) {
            host.publish_json(&summary);
            self.published = Some(line);
        }
    }

    /// Runs the views again and sends those whose answer changed.
    fn refresh_views(&mut self, host: &Handle, only: Option<&(String, String)>) {
        let today = self.today();
        if only.is_none() {
            self.day.clone_from(&today);
        }
        let Some(vault) = &self.vault else {
            return;
        };
        let Some(index) = vault.reader() else {
            return;
        };
        let origin = if only.is_some() {
            host.origin()
        } else {
            Origin::default()
        };
        for (key, view) in self.views.iter_mut() {
            if only.is_some_and(|only| only != key) {
                continue;
            }
            let kind = view.query.get("kind").and_then(Value::as_str).unwrap_or("");
            if kind == "search" {
                let force_send = view.sent.is_none();
                view.sent = Some(String::new());
                vault.submit_search(
                    view.owner.clone(),
                    view.id.clone(),
                    &view.query,
                    host.clone(),
                    origin,
                    force_send,
                );
                continue;
            }
            let started = Instant::now();
            let answer = match views::run(
                vault.root(),
                index,
                #[cfg(feature = "history")]
                vault.history(),
                &view.query,
                &today,
            ) {
                Ok(data) => data,
                Err(problem) => json!({ "error": problem.to_string() }),
            };
            // Links a person took out are what they removed: an agent is not
            // told of them.
            let mut answer = answer;
            live::annotate(&mut self.live, vault, kind, &mut answer);
            if !self.editors.contains(&view.owner) {
                views::forget_refused(&mut answer);
            }
            slow(
                "view",
                &format!("{}/{} {kind}", view.owner, view.id),
                started,
            );
            let print = views::fingerprint(&answer);
            if view.sent.as_ref() == Some(&print) {
                continue;
            }
            let first = view.sent.is_none();
            view.sent = Some(print);
            // A note whose new text is what this provider just wrote for
            // this same editor: it has it (or newer), so leave its text
            // alone. Any other editor showing the note takes the new text.
            let path = answer
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let hash = answer.get("hash").and_then(Value::as_str);
            let own_write = !first
                && self.written.get(&path).is_some_and(|(written, by)| {
                    Some(written.as_str()) == hash && *by == view.owner
                });
            if own_write && let Some(object) = answer.as_object_mut() {
                object.remove("text");
                object.insert("own".to_string(), Value::Bool(true));
            } else if let Some(text) = answer.get("text").and_then(Value::as_str) {
                self.known
                    .insert((view.owner.clone(), path.clone()), text.to_string());
            }
            let message = json!({ "view": view.id, "data": answer });
            tracing::debug!(target: "commonplace", view = %view.id, owner = %view.owner, bytes = message.to_string().len(), "sent");
            send(host, &view.owner, message);
        }
        self.live.send_changes(host, index, only.is_none());
    }

    fn changed(&mut self, host: &Handle) {
        self.version += 1;
        self.refresh_views(host, None);
        self.publish(host);
    }

    /// Today, `2026-11-10`: the clock's, or in tests the one set.
    fn today(&self) -> String {
        #[cfg(test)]
        if let Some(day) = &self.clock {
            return day.clone();
        }
        today()
    }
}

impl Native for Provider {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.editors = Self::mods_in(host, "editors").into_iter().collect();
        self.readers = to_json(host.settings())
            .get("readers")
            .map(|_| Self::mods_in(host, "readers").into_iter().collect());
        self.open_first(host);
        self.publish(host);
        Ok(())
    }

    fn tick(&mut self, host: &Handle) {
        let started = Instant::now();
        self.tick_inner(host);
        slow("tick", "", started);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let started = Instant::now();
        let message = to_json(&message);
        let what = message
            .as_object()
            .and_then(|object| object.keys().find(|key| *key != "id" && *key != "again"))
            .cloned()
            .unwrap_or_default();
        // Before the live blocks, whose queries read the vault too.
        let reads = message.get("watch").is_some() || message.get("live").is_some();
        if reads && !self.may_read(from) {
            let id = message["watch"]["id"].as_str().unwrap_or("view");
            let problem =
                format!("{from} may not read the vault (providers/notes [settings] readers)");
            send(
                host,
                from,
                json!({ "view": id, "data": { "error": problem } }),
            );
            return;
        }
        let kind = message
            .get("watch")
            .and_then(|watch| watch.get("kind"))
            .and_then(Value::as_str)
            .map(|kind| format!(" {kind}"))
            .unwrap_or_default();
        self.receive_live_first(host, from, message);
        slow("receive", &format!("{from}: {what}{kind}"), started);
    }
}

impl Provider {
    fn tick_inner(&mut self, host: &Handle) {
        self.look_for_missing(host);
        let mut changed = false;
        if self.scan_pending
            && let Some(vault) = &self.vault
        {
            self.scan_pending = false;
            self.scan_in_flight = true;
            vault.request_scan(true);
        }
        let events = self
            .vault
            .as_ref()
            .map(VaultSession::drain_background)
            .unwrap_or_default();
        for event in events {
            match event {
                BackgroundEvent::ScanFinished {
                    initial,
                    changed: scan_changed,
                    error,
                } => {
                    self.scan_in_flight = false;
                    self.scanned = Some(Instant::now());
                    if initial {
                        self.indexing = false;
                        changed = true;
                    }
                    if let Some(problem) = error {
                        host.fail(format!("indexing: {problem}"));
                    }
                    if scan_changed {
                        changed = true;
                    }
                },
                BackgroundEvent::RefreshFinished {
                    changed: refresh_changed,
                } => {
                    if refresh_changed {
                        changed = true;
                    }
                },
            }
        }
        if self.flush(host, false) {
            changed = true;
            #[cfg(feature = "history")]
            {
                self.journal_dirty = Some(Instant::now());
            }
        }
        // Past midnight: today's views (the journal, Today) move on.
        if self.day != self.today() {
            changed = true;
        }
        let mut rescan =
            !self.scan_in_flight && self.scanned.is_some_and(|at| at.elapsed() >= RESCAN);
        if let (Some(watch), Some(vault)) = (&self.watch, &self.vault) {
            let seen = watch.drain();
            // Whatever moved, even what only a scan can tell.
            #[cfg(feature = "history")]
            if self.cut_short.is_some()
                && (seen.rescan || (seen.notes.iter()).any(|path| crate::wiki::agent_writes(path)))
            {
                self.cut_short = Some(Instant::now());
            }
            rescan |= seen.rescan;
            if rescan {
                self.scan_in_flight = true;
                vault.request_scan(false);
            } else {
                let paths: BTreeSet<String> = seen
                    .notes
                    .into_iter()
                    .filter(|path| !self.pending.keys().any(|(_, pending)| pending == path))
                    .collect();
                if !paths.is_empty() {
                    vault.request_refresh(paths);
                    #[cfg(feature = "history")]
                    {
                        self.external_dirty = Some(Instant::now());
                    }
                }
            }
        } else if rescan && let Some(vault) = &self.vault {
            self.scan_in_flight = true;
            vault.request_scan(false);
        }
        #[cfg(feature = "history")]
        if self.run_elsewhere_ended(host) {
            changed = true;
        }
        #[cfg(feature = "history")]
        if self
            .external_dirty
            .is_some_and(|at| at.elapsed() >= EXTERNAL_QUIET)
            && let Some(vault) = &self.vault
        {
            self.external_dirty = None;
            if !self.importing() && vault.absorb_external().ok().flatten().is_some() {
                changed = true;
                self.journal_dirty = Some(Instant::now());
            }
        }
        #[cfg(feature = "history")]
        if self
            .journal_dirty
            .is_some_and(|at| at.elapsed() >= JOURNAL_QUIET)
            && self.pending.is_empty()
        {
            self.journal_dirty = None;
            let today = self.today();
            if let Some(vault) = &self.vault {
                if !self.importing() && vault.absorb_external().ok().flatten().is_some() {
                    changed = true;
                }
                if vault.sync_journal_day(&today).unwrap_or(false) {
                    changed = true;
                }
            }
        }
        if self.import_finished(host) {
            changed = true;
        }
        changed |= self.enhance_finished(host);
        if changed {
            self.changed(host);
        } else {
            self.publish(host);
        }
    }

    fn receive_inner(&mut self, host: &Handle, from: &str, message: Value) {
        if let Some(watch) = message.get("watch") {
            let id = watch
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("view")
                .to_string();
            let key = (from.to_string(), id.clone());
            // A diff shows text a person may since have removed: only their
            // own editors may read it.
            let kind = watch.get("kind").and_then(Value::as_str);
            if matches!(kind, Some("diff" | "wiki-run")) && self.automated(from) {
                send(
                    host,
                    from,
                    json!({ "view": id, "data": { "error": "only [settings] editors may watch diffs" } }),
                );
                return;
            }
            let unchanged = self
                .views
                .get(&key)
                .is_some_and(|view| view.query == *watch);
            if !unchanged && let Some(problem) = quota::refusal(&self.views, &key, watch) {
                send(
                    host,
                    from,
                    json!({ "view": id, "data": { "error": problem } }),
                );
                return;
            }
            if !unchanged {
                let was_search = self.views.get(&key).is_some_and(|view| {
                    view.query.get("kind").and_then(Value::as_str) == Some("search")
                });
                let is_search = watch.get("kind").and_then(Value::as_str) == Some("search");
                if was_search
                    && !is_search
                    && let Some(vault) = &self.vault
                {
                    vault.cancel_search(&key);
                }
                self.views.insert(key.clone(), View {
                    owner: from.to_string(),
                    id,
                    query: watch.clone(),
                    sent: None,
                });
            } else if message
                .get("again")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                && let Some(view) = self.views.get_mut(&key)
            {
                // A mod that lost what it had (reloaded): answer again.
                view.sent = None;
            } else {
                // Asked the same with no `again`, it already has the answer:
                // running the view again would only cost the provider.
                return;
            }
            self.refresh_views(host, Some(&key));
            return;
        }
        if let Some(id) = message.get("unwatch").and_then(Value::as_str) {
            let key = (from.to_string(), id.to_string());
            self.views.remove(&key);
            if let Some(vault) = &self.vault {
                vault.cancel_search(&key);
            }
            return;
        }
        let reply = message.get("id").cloned().unwrap_or(Value::Null);
        if !Self::writers(host).iter().any(|writer| writer == from) {
            send(
                host,
                from,
                json!({ "reply": reply, "ok": false, "error": format!("{from} may not change the vault (providers/notes [settings] writers)") }),
            );
            return;
        }
        if let Some(save) = message.get("save") {
            let path = save
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let text = save
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let base = save.get("base").and_then(Value::as_str).map(str::to_string);
            self.hold(from, path, text, base, reply);
            return;
        }
        if let Some(path) = message.get("open_vault").and_then(Value::as_str) {
            self.open_vault(host, from, &reply, path);
            return;
        }
        if let Some(import) = message.get("import") {
            self.start_import(host, from, reply, import);
            return;
        }
        if let Some(enhance) = message.get("enhance") {
            self.start_enhance(host, from, reply, enhance);
            return;
        }
        // Everything else changes files now: write waiting edits first.
        self.flush(host, true);
        #[cfg(feature = "history")]
        if let Some(wiki) = message.get("wiki") {
            self.wiki(host, from, reply, wiki);
            return;
        }
        // An edit that could not be written would come back as the note
        // once writing works: a note still holding one is not moved away.
        if let Some(path) = save::moves_away(&message).filter(|path| self.unsaved(path)) {
            send(
                host,
                from,
                json!({ "reply": reply, "ok": false, "path": path, "error": format!("{path} has an edit not saved yet; try again once it is") }),
            );
            return;
        }
        let today = self.today();
        let automated = self.automated(from);
        let Some(vault) = &mut self.vault else {
            send(
                host,
                from,
                json!({ "reply": reply, "ok": false, "error": "no vault" }),
            );
            return;
        };
        let answer = vault.acting_as(automated, |vault| actions::act(vault, &message, &today));
        let ok = answer.is_ok();
        let is_journal_sync = message.get("journal_sync").is_some();
        let mut answer = match answer {
            Ok(answer) => answer,
            Err(problem) => json!({ "ok": false, "error": problem.to_string() }),
        };
        #[cfg(feature = "history")]
        if ok && !is_journal_sync {
            self.journal_dirty = Some(Instant::now());
        }
        let _ = (ok, is_journal_sync);
        if let Some(object) = answer.as_object_mut() {
            object.insert("reply".to_string(), reply);
        }
        send(host, from, answer);
        self.changed(host);
    }
}

impl Provider {
    /// The wiki loop's messages (see `wiki`): a person's, never an agent's.
    #[cfg(feature = "history")]
    fn wiki(&mut self, host: &Handle, from: &str, reply: Value, message: &Value) {
        let today = self.today();
        let answer = match &self.vault {
            _ if self.automated(from) => {
                Err("only [settings] editors may run the wiki".to_string())
            },
            None => Err("no vault".to_string()),
            // Its agent may still be writing: the tick salvages it once quiet.
            Some(vault) if vault.run_lock().going() == Going::CutShort => Err(
                "the app with a wiki run quit; what it wrote is being kept for review, try again in a moment".to_string(),
            ),
            Some(vault) => wiki::act(vault, message, &today).map_err(|problem| problem.to_string()),
        };
        let mut answer = answer.unwrap_or_else(|error| json!({ "ok": false, "error": error }));
        if let Some(object) = answer.as_object_mut() {
            object.entry("ok").or_insert(Value::Bool(true));
            object.insert("action".to_string(), json!("wiki"));
            object.insert("reply".to_string(), reply);
        }
        send(host, from, answer);
        // Another app that quit during the run left its held saves here.
        if message.get("finish").is_some()
            && let Some(vault) = &mut self.vault
            && !vault.wiki_held()
        {
            wiki::recover(vault);
        }
        // A run that ended lets go of the saves it held: tried now, so the
        // editor's "Not saved" clears at once and not after the backoff.
        if self.vault.as_ref().is_some_and(|vault| !vault.wiki_held()) {
            self.retry_held(host);
        }
        self.changed(host);
    }

    /// Whether a wiki run another app had going has ended since the last
    /// tick. One that app quit in the middle of is salvaged here, and the
    /// saves and outside edits the run held back are taken in.
    #[cfg(feature = "history")]
    fn run_elsewhere_ended(&mut self, host: &Handle) -> bool {
        let Some(vault) = &mut self.vault else {
            return false;
        };
        match vault.run_lock().awaited() {
            Some(Going::No) => {},
            // The agent can outlive its app a little: until its pages are
            // quiet they stay the run's, never taken for the person's.
            Some(Going::CutShort) => {
                let quiet = self.cut_short.get_or_insert_with(Instant::now);
                if quiet.elapsed() < CUT_SHORT_QUIET {
                    return false;
                }
            },
            _ => {
                self.cut_short = None;
                return false;
            },
        }
        self.cut_short = None;
        wiki::recover(vault);
        self.external_dirty = Some(Instant::now());
        self.retry_held(host);
        true
    }

    fn start_import(&mut self, host: &Handle, from: &str, reply: Value, import: &Value) {
        let source = import.get("source").and_then(Value::as_str).unwrap_or("");
        if source != "apple-notes" {
            send(
                host,
                from,
                json!({ "reply": reply, "action": "import", "ok": false, "error": format!("no importer for {source:?}") }),
            );
            return;
        }
        let Some(vault) = &self.vault else {
            return;
        };
        if self.import.lock().is_ok_and(|state| state.running) {
            send(
                host,
                from,
                json!({ "reply": reply, "action": "import", "ok": false, "error": "an import is already running" }),
            );
            return;
        }
        let into = import
            .get("into")
            .and_then(Value::as_str)
            .unwrap_or("notes")
            .to_string();
        let export = import
            .get("export")
            .and_then(Value::as_str)
            .filter(|path| !path.is_empty())
            .map(expand);
        let dry_run = import
            .get("dry_run")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let root = vault.root().to_path_buf();
        let state = Arc::clone(&self.import);
        if let Ok(mut state) = state.lock() {
            *state = ImportState {
                running: true,
                phase: "Reading Notes.app".to_string(),
                owner: from.to_string(),
                reply,
                vault: Some(root.clone()),
                ..ImportState::default()
            };
        }
        let worker = Arc::clone(&state);
        std::thread::spawn(move || {
            let result =
                actions::import_apple_notes(&root, &into, export.as_deref(), dry_run, &worker);
            if let Ok(mut state) = worker.lock() {
                state.running = false;
                state.finished = true;
                match result {
                    Ok(report) => state.report = Some(report),
                    Err(problem) => state.error = Some(problem.to_string()),
                }
            }
        });
        self.publish(host);
    }

    /// Whether an import is writing notes, or wrote them and is not yet
    /// recorded: the external sweep waits so as not to take them as a
    /// person's edits.
    fn importing(&self) -> bool {
        self.import
            .lock()
            .is_ok_and(|state| state.running || state.finished)
    }

    /// Answers the mod that asked once an import ends; true when it wrote notes.
    fn import_finished(&mut self, host: &Handle) -> bool {
        let Ok(mut state) = self.import.lock() else {
            return false;
        };
        let progress = format!("{}/{}/{}", state.phase, state.done, state.total);
        let moved = self.last_import.as_ref() != Some(&progress);
        self.last_import = Some(progress);
        if !state.finished {
            drop(state);
            if moved {
                self.publish(host);
            }
            return false;
        }
        state.finished = false;
        let answer = json!({ "reply": state.reply, "action": "import", "ok": state.error.is_none(), "report": state.report, "error": state.error });
        let owner = state.owner.clone();
        let target_vault = state.vault.clone();
        #[cfg(feature = "history")]
        let written = std::mem::take(&mut state.written);
        drop(state);
        send(host, &owner, answer);
        let same_vault = self
            .vault
            .as_ref()
            .is_some_and(|vault| target_vault.as_deref() == Some(vault.root()));
        if same_vault && let Some(vault) = &self.vault {
            // The import's notes are its own, whichever mod asked: never
            // left for the external sweep to credit to the person.
            #[cfg(feature = "history")]
            match vault.record_import(&written) {
                Ok(()) => self.journal_dirty = Some(Instant::now()),
                Err(problem) => {
                    tracing::warn!(target: "commonplace", "recording the import: {problem}");
                },
            }
            self.scan_in_flight = true;
            vault.request_scan(false);
        }
        same_vault
    }
}

/// Logs how long `what` took: at debug always, at info past 30 ms, so a
/// slow step shows without asking (`RUST_LOG=commonplace=debug` for all).
pub(super) fn slow(what: &str, detail: &str, started: Instant) {
    let took = started.elapsed();
    let ms = took.as_secs_f64() * 1000.0;
    if took >= Duration::from_millis(30) {
        tracing::info!(target: "commonplace", ms = format!("{ms:.1}"), "{what} {detail}");
    } else {
        tracing::debug!(target: "commonplace", ms = format!("{ms:.1}"), "{what} {detail}");
    }
}

fn send(host: &Handle, to: &str, value: Value) {
    match moonframe_providers::from_json(&value) {
        Ok(data) => host.send(to, data),
        Err(problem) => host.send(
            to,
            moonframe_providers::from_json(&json!({ "error": problem.to_string() }))
                .unwrap_or_default(),
        ),
    }
}

pub(super) fn send_to_origin(host: &Handle, origin: Origin, to: &str, value: Value) {
    match moonframe_providers::from_json(&value) {
        Ok(data) => host.send_to_origin(origin, to, data),
        Err(problem) => host.send_to_origin(
            origin,
            to,
            moonframe_providers::from_json(&json!({ "error": problem.to_string() }))
                .unwrap_or_default(),
        ),
    }
}

/// Today in the local time zone, `2026-11-10`.
fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}
