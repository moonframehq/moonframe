//! Live file browser. `open_dir` and `watch` select folders; `sort`,
//! `descending`, `show_hidden` and `filter` change only the in-memory index.
//! `preview` is independent of directory reads. `writers` grants filesystem
//! access, including `open`, `mkdir`, `rename`, `duplicate`, `copy`, `move`
//! and `trash`. All publication happens on one coordinator, never a UI thread.

// keep-sorted start
mod agent;
mod clipboard;
#[cfg(all(feature = "desktop", unix))]
mod collection;
mod desktop;
mod dir;
mod follow;
mod identity;
mod listing;
mod locations;
mod navigation;
#[cfg(all(feature = "desktop", unix))]
pub mod offer;
mod operations;
mod ops;
mod preview;
#[cfg(test)]
mod tests;
pub mod thumbs;
#[cfg(test)]
mod ui_tests;
#[cfg(feature = "desktop")]
pub mod undo;
mod viewport;
mod watch;
mod workers;
// keep-sorted end

use {
    dir::{SortBy, expand_path},
    listing::{Cache, Options},
    locations::{home_dir, locations},
    moonframe_core::Data,
    moonframe_providers::{Handle, Native, from_json},
    preview::open_default,
    serde_json::Value,
    std::{
        collections::BTreeSet,
        path::{Path, PathBuf},
        sync::mpsc::Sender,
    },
    watch::DirWatcher,
    workers::{Event, Runtime, Transfer, Workers},
};

pub use {
    clipboard::{ClipboardMoves, FileClipboard},
    desktop::FileServices,
};

#[cfg(all(feature = "desktop", unix))]
pub use collection::FolderCollections;

pub use agent::{
    Session as AgentSession, serve_stdio as serve_cabinet_stdio, session as agent_session,
};

/// The host supplies the same private image root that the renderer accepts.
pub fn with_images(images: PathBuf) -> Box<dyn Native> {
    with_file_clipboard(images, None)
}

/// Installs the host's file clipboard. Only the configured file-exchange
/// writer can request a paste or publish file URLs.
pub fn with_file_clipboard(
    images: PathBuf,
    board: Option<Box<dyn FileClipboard>>,
) -> Box<dyn Native> {
    with_services(images, board, None, ClipboardMoves::default())
}

pub fn with_services(
    images: PathBuf,
    board: Option<Box<dyn FileClipboard>>,
    services: Option<FileServices>,
    moves: ClipboardMoves,
) -> Box<dyn Native> {
    Box::new(Runtime {
        moves,
        services,
        images: Some(images),
        board,
        sender: None,
        #[cfg(all(feature = "desktop", unix))]
        folders: None,
    })
}

/// [`with_services`], also serving the open folder to clients the host grants
/// it to. See [`FolderCollections`].
#[cfg(all(feature = "desktop", unix))]
pub fn with_collections(
    images: PathBuf,
    board: Option<Box<dyn FileClipboard>>,
    services: Option<FileServices>,
    moves: ClipboardMoves,
    folders: FolderCollections,
) -> Box<dyn Native> {
    Box::new(Runtime {
        moves,
        services,
        images: Some(images),
        board,
        folders: Some(folders),
        sender: None,
    })
}

pub fn native() -> Box<dyn Native> {
    Box::new(Runtime::default())
}

#[derive(Default)]
struct Provider {
    home: PathBuf,
    active: PathBuf,
    extra_paths: Vec<PathBuf>,
    writers: BTreeSet<String>,
    exchange: clipboard::Exchange,
    desktop: desktop::Desktop,
    show_hidden: bool,
    sort: SortBy,
    descending: bool,
    query: String,
    cache: Cache,
    navigation: navigation::Navigation,
    follow: follow::Follow,
    #[cfg(all(feature = "desktop", unix))]
    folders: collection::Publisher,
    tab: i64,
    viewport: viewport::Viewport,
    agent: agent::Share,
    assistant: Option<String>,
    locations: Option<Data>,
    free: String,
    preview_path: Option<PathBuf>,
    preview_id: u64,
    preview: Option<Data>,
    last_error: Option<String>,
    watcher: Option<DirWatcher>,
    workers: Option<Workers>,
    scanning: Option<u64>,
    rescan: bool,
    transfers: usize,
    operations: operations::Operations,
    move_receipt: Option<Data>,
    last: Option<Data>,
}

impl Provider {
    fn start(&mut self, host: &Handle, tx: &Sender<Event>) {
        self.home = home_dir();
        self.assistant = host
            .settings()
            .get("assistant")
            .and_then(Data::as_str)
            .map(str::to_owned);
        if let Some(Data::List(list)) = host.settings().get("writers") {
            self.writers = list
                .iter()
                .filter_map(Data::as_str)
                .map(str::to_owned)
                .collect();
        }
        self.exchange.owner = host
            .settings()
            .get("file_exchange")
            .and_then(Data::as_str)
            .filter(|owner| self.writers.contains(*owner))
            .map(str::to_owned);
        self.active = host
            .settings()
            .get("start")
            .and_then(Data::as_str)
            .map(|raw| navigation::folder_path(raw, &self.home))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| self.home.clone());
        self.workers = Some(Workers::start(tx, self.desktop.services));
        self.watcher = DirWatcher::new(tx.clone()).ok();
        self.navigate();
        self.locations = from_json(&locations(&self.home)).ok();
        self.publish(host);
    }

    fn watched_paths(&self) -> Vec<PathBuf> {
        let mut paths = vec![self.active.clone()];
        for p in self.extra_paths.iter().chain(&self.navigation.expanded) {
            if !paths.contains(p) {
                paths.push(p.clone());
            }
        }
        paths
    }

    fn navigate(&mut self) {
        let paths = self.watched_paths();
        self.cache.retain(&paths);
        if let Some(watcher) = &mut self.watcher {
            watcher.set_paths(&paths);
        }
        self.rescan = false;
        self.scanning = self.workers.as_ref().map(|w| w.scan(paths));
    }

    // A watcher burst during a scan needs at most one follow-up. Do not
    // cancel in-flight work on every event in a busy destination folder.
    fn refresh(&mut self) {
        if self.scanning.is_some() {
            self.rescan = true;
        } else {
            self.navigate();
        }
    }

    fn request_preview(&mut self, path: Option<PathBuf>, stepping: bool) {
        self.preview_id += 1;
        self.viewport.preview(None);
        self.preview = None;
        self.preview_path = path;
        if let Some(w) = &self.workers {
            w.preview(self.preview_id, self.preview_path.clone(), stepping);
        }
    }

    fn snapshot(&mut self) -> Data {
        let mut dirs = Vec::new();
        let mut options = Options {
            sort: self.sort,
            descending: self.descending,
            show_hidden: self.show_hidden,
            query: self.query.clone(),
        };
        for path in self.watched_paths() {
            let key = path.to_string_lossy().into_owned();
            let data = self.cache.view(&path, &options).unwrap_or_else(|| {
                Data::map([("loading", true.into()), ("path", key.clone().into())])
            });
            dirs.push((key, data));
            options.query.clear(); // Ancestor columns must still show the route here.
        }
        if let Some((_, root)) = dirs.first_mut() {
            self.tree_view(root);
        }
        let follow = self.follow_view();
        Data::map([
            ("tab", self.tab.into()),
            ("follow", follow),
            ("jump", self.navigation.jump.clone().unwrap_or_default()),
            (
                "suggestions",
                self.navigation.suggestions.clone().unwrap_or_default(),
            ),
            ("hover", self.navigation.hover.clone().unwrap_or_default()),
            ("home", self.home.to_string_lossy().into_owned().into()),
            ("path", self.active.to_string_lossy().into_owned().into()),
            ("show_hidden", self.show_hidden.into()),
            ("sort", self.sort.as_str().into()),
            ("descending", self.descending.into()),
            ("filter", self.query.clone().into()),
            ("free_label", self.free.clone().into()),
            (
                "file_exchange",
                self.exchange.owner.clone().map_or(Data::Nil, Data::String),
            ),
            (
                "system_clipboard",
                (self.exchange.owner.is_some() && self.exchange.board.is_some()).into(),
            ),
            ("desktop", self.desktop.services.is_some().into()),
            ("chooser", self.desktop.chooser()),
            ("reveal", self.desktop.reveal.clone().unwrap_or(Data::Nil)),
            ("locations", self.locations.clone().unwrap_or(Data::Nil)),
            ("directories", Data::map(dirs)),
            ("thumbnails", self.viewport.images.clone()),
            ("covers", self.viewport.covers.clone()),
            ("agent_mcp", self.agent.enabled().into()),
            ("preview", self.preview.clone().unwrap_or(Data::Nil)),
            (
                "move_receipt",
                self.move_receipt.clone().unwrap_or(Data::Nil),
            ),
            ("operation", self.operations.view()),
            ("trash_count", (self.operations.trash_count as i64).into()),
            ("transfers", (self.transfers as i64).into()),
            (
                "error",
                self.last_error.clone().map_or(Data::Nil, Data::String),
            ),
        ])
    }

    fn share_listing(&self) {
        if !self.agent.enabled() {
            return;
        }
        // Never include the user's home or other ancestor columns just because
        // they are visible in Miller view. Only share the opted-in folder.
        let raw = self.cache.raw(&self.active);
        self.agent.publish(agent::Input {
            active: self.active.clone(),
            show_hidden: false,
            dirs: vec![agent::DirInput {
                path: self.active.clone(),
                entries: raw.as_ref().map(|r| r.0.clone()),
                error: raw.and_then(|r| r.1),
            }],
        });
    }

    fn publish(&mut self, host: &Handle) {
        let data = self.snapshot();
        if self.last.as_ref() != Some(&data) {
            self.last = Some(data.clone());
            host.publish(data);
        }
    }

    fn handle(&mut self, host: &Handle, event: Event) {
        match event {
            Event::Message(from, msg) => match self.apply_message(&from, &msg) {
                Ok(false) => return,
                Ok(true) => {},
                Err(e) => self.last_error = Some(e),
            },
            Event::Changed => {
                let missed = self.watcher.as_ref().is_some_and(|w| w.acknowledge());
                #[cfg(all(feature = "desktop", unix))]
                self.folders.missed(missed);
                #[cfg(not(all(feature = "desktop", unix)))]
                let _ = missed;
                self.refresh();
                return;
            },
            Event::Thumbnails => self.viewport.collect(),
            Event::Partial(id, path, rows) if self.scanning == Some(id) => {
                if !self.cache.store_partial(path, rows) {
                    return;
                }
            },
            Event::Listing(id, path, rows, free) if self.scanning == Some(id) => {
                if path == self.active {
                    self.free = free;
                }
                let active = path == self.active;
                let changed = self.cache.store(path, rows);
                #[cfg(all(feature = "desktop", unix))]
                if active {
                    self.folders.publish(&self.active, &self.cache);
                }
                if changed && active {
                    self.viewport.clear();
                    self.share_listing();
                    if self.preview_path.is_some() {
                        self.request_preview(self.preview_path.clone(), false);
                    }
                }
            },
            Event::Scanned(id) if self.scanning == Some(id) => {
                self.scanning = None;
                if self.rescan {
                    self.navigate();
                }
                return;
            },
            Event::Preview(id, value, image) if id == self.preview_id => {
                self.viewport.preview(self.preview_path.clone().zip(image));
                self.preview = from_json(&value).ok()
            },
            Event::Progress(update) => self.operations.update(update),
            Event::Transferred(mut finished) => {
                if finished.receipt.is_some() {
                    self.move_receipt = finished.receipt.take();
                }
                self.transfers -= 1;
                if let Err(e) = &finished.result {
                    self.last_error = Some(e.clone());
                }
                self.operations.finish(*finished);
                self.refresh();
            },
            _ => return, // superseded scan/preview
        }
        self.publish(host);
    }

    fn apply_message(&mut self, from: &str, msg: &Value) -> Result<bool, String> {
        let Some(obj) = msg.as_object() else {
            return Ok(false);
        };
        if let Some(enabled) = msg["agent_mcp"].as_bool() {
            if self.assistant.as_deref() != Some(from) {
                return Err("not an authorized assistant".into());
            }
            if enabled && msg["scope"].as_str().map(Path::new) != Some(self.active.as_path()) {
                return Err("folder changed before sharing".into());
            }
            self.agent.set_enabled(enabled);
            self.share_listing();
            return Ok(true);
        }
        if !self.writers.contains(from)
            && obj.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "sort" | "descending" | "show_hidden" | "filter" | "clear_error" | "refresh"
                )
            })
        {
            return Err(format!("mod `{from}` is not permitted to access files"));
        }
        if let Some(request) = obj.get("type_select") {
            return Ok(self.type_select(request));
        }
        if let Some(request) = obj.get("follow") {
            return Ok(self.follow_message(request));
        }
        if let Some(text) = msg["complete"].as_str() {
            self.navigation.suggestions = Some(navigation::suggest(text, &self.home, &self.active));
            return Ok(true);
        }
        if msg["clear_hover"] == true {
            self.hover_folder(&Value::Null);
        }
        if let Some(hover) = obj.get("hover") {
            return Ok(self.hover_folder(hover));
        }
        if let Some(request) = obj.get("operation") {
            return self.operation(request);
        }
        if let Some(paths) = obj.get("put_back") {
            if paths == true {
                self.enqueue(Transfer::PutBack(Vec::new()))?;
                return Ok(true);
            }
            if !paths.is_array() {
                return Err("Select items to restore".into());
            }
            let selected = path_list(Some(paths), &self.home);
            if selected.is_empty() || paths.as_array().is_some_and(|a| a.len() != selected.len()) {
                return Err("Invalid restore selection".into());
            }
            self.enqueue(Transfer::PutBack(selected))?;
            return Ok(true);
        }
        if let Some(request) = obj.get("desktop") {
            return self.desktop_message(request);
        }
        if let Some(request) = obj.get("clipboard") {
            return self.clipboard_message(from, request);
        }
        if let Some(request) = obj.get("thumbs") {
            if request == false {
                self.viewport.clear_tiles();
                return Ok(true);
            }
            let dir = self
                .last
                .as_ref()
                .and_then(|fs| fs.get("directories"))
                .and_then(|dirs| dirs.get(self.active.to_str()?));
            return Ok(dir.is_some_and(|dir| self.viewport.request(request, dir, &self.cache)));
        }
        if obj.get("clear_error").and_then(Value::as_bool) == Some(true) {
            self.last_error = None;
        }
        let mut navigate = false;
        if let Some(path) = msg["open_dir"].as_str() {
            let mut next = navigation::folder_path(path, &self.home);
            if !next.is_dir() {
                let error = format!("not a folder: {}", next.display());
                if !msg["tab"].is_i64() {
                    return Err(error);
                }
                // An inactive tab can outlive its folder. Acknowledge its
                // id so the user can still navigate or close it.
                self.last_error = Some(error);
                next = self.active.clone();
            }
            if self.active != next {
                self.agent.set_enabled(false);
                #[cfg(all(feature = "desktop", unix))]
                self.folders.leave();
            }
            self.follow.clear();
            self.viewport.clear();
            self.desktop.close();
            self.navigation.expanded.clear();
            self.extra_paths.clear();
            self.navigation.jump = None;
            self.navigation.suggestions = None;
            self.tab = msg["tab"].as_i64().unwrap_or(self.tab);
            self.active = next;
            self.free.clear();
            self.request_preview(None, false);
            navigate = true;
        }
        if let Some(paths) = msg["watch"].as_array() {
            let paths: Vec<_> = paths
                .iter()
                .filter_map(Value::as_str)
                .take(6)
                .map(|s| navigation::folder_path(s, &self.home))
                .filter(|p| p.is_dir())
                .collect();
            if paths != self.extra_paths {
                self.extra_paths = paths;
                navigate = true;
            }
        }
        if let Some(paths) = obj.get("expanded") {
            self.expand_rows(paths)?;
            navigate = true;
        }
        if navigate {
            self.navigate();
        }
        if let Some(hidden) = msg["show_hidden"].as_bool() {
            self.show_hidden = hidden;
        }
        if let Some(sort) = msg["sort"].as_str() {
            self.sort = SortBy::parse(Some(sort));
        }
        if let Some(desc) = msg["descending"].as_bool() {
            self.descending = desc;
        }
        if let Some(query) = msg["filter"].as_str() {
            self.query = query.to_owned();
        }
        if let Some(preview) = obj.get("preview") {
            let next = preview
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| expand_path(s, &self.home));
            let stepping = msg["stepping"].as_bool() == Some(true);
            if next != self.preview_path || (!stepping && next.is_some() && self.preview.is_none())
            {
                self.request_preview(next, stepping);
            }
        }
        if let Some(raw) = msg["open"].as_str() {
            open_default(&expand_path(raw, &self.home))?;
        }
        if msg["refresh"].as_bool() == Some(true) {
            self.locations = from_json(&locations(&self.home)).ok();
            self.refresh();
        }
        if let Some(mk) = msg["mkdir"].as_object() {
            let parent = mk
                .get("parent")
                .and_then(Value::as_str)
                .map(|s| expand_path(s, &self.home))
                .unwrap_or_else(|| self.active.clone());
            self.enqueue(Transfer::MakeFolder(
                parent,
                mk.get("name").and_then(Value::as_str).map(str::to_owned),
            ))?;
        }
        if let Some(rn) = msg["rename"].as_object() {
            let path = rn
                .get("path")
                .and_then(Value::as_str)
                .ok_or("rename requires path")?;
            let name = rn
                .get("name")
                .and_then(Value::as_str)
                .ok_or("rename requires name")?;
            self.enqueue(Transfer::Rename(
                expand_path(path, &self.home),
                name.to_owned(),
            ))?;
        }
        if let Some(redo) = msg["replay"].as_bool() {
            self.enqueue(Transfer::Replay(redo))?;
        }
        if let Some(raw) = msg["duplicate"].as_str() {
            self.enqueue(Transfer::Duplicate(vec![expand_path(raw, &self.home)]))?;
        } else if msg["duplicate"].is_array() {
            self.enqueue(Transfer::Duplicate(path_list(
                obj.get("duplicate"),
                &self.home,
            )))?;
        }
        for key in ["copy", "drop", "move"] {
            if let Some(op) = msg[key].as_object() {
                let sources = path_list(op.get("sources"), &self.home);
                let dest = op
                    .get("dest_dir")
                    .and_then(Value::as_str)
                    .map(|s| expand_path(s, &self.home))
                    .unwrap_or_else(|| self.active.clone());
                if !sources.is_empty() {
                    if key == "copy" {
                        self.enqueue(Transfer::Copy(sources, dest))?;
                    } else if key == "drop" {
                        self.enqueue(Transfer::Drop(sources, dest))?;
                    } else {
                        let ticket = op.get("ticket").and_then(Value::as_u64);
                        if let Err(error) = self.enqueue(Transfer::Move(sources, dest, ticket)) {
                            self.move_receipt =
                                ticket.map(|id| workers::move_receipt(id, Vec::new()));
                            return Err(error);
                        }
                    }
                }
            }
        }
        let trash = path_list(obj.get("trash"), &self.home);
        if !trash.is_empty() {
            self.enqueue(Transfer::Trash(trash))?;
        }
        Ok(true)
    }
}

fn path_list(value: Option<&Value>, home: &Path) -> Vec<PathBuf> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|s| expand_path(s, home))
        .collect()
}
