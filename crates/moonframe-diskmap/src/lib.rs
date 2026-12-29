//! Native Storage Map provider backed by `disktree-scanner` and
//! `disktree-core`.
//!
//! Runs zero filesystem work while idle. When a mod requests `{ scan = path }`
//! (or `{ focus = path }`), the provider launches a background
//! `disktree-scanner` stale-while-revalidate session, streams live progress and
//! preview tiles, and projects the resulting `Tree` through
//! `disktree_core::treemap::layout`, directory classification and reclaimable
//! insights. Switching focus inside the scanned root, toggling allocated vs.
//! logical bytes vs. file count, or changing nesting depth runs instantaneously
//! in memory without re-scanning disk.
//!
//! With `[settings] readers`, each of those mods gets a map of its own that no
//! other mod sees (`maps`).

// keep-sorted start
mod layout;
mod maps;
#[cfg(test)]
mod tests;
// keep-sorted end

use {
    disktree_core::{
        scan::{ScanHandle, ScanOptions, ScanSnapshot, ScanUpdate},
        size::human_bytes,
        tree::Tree,
    },
    disktree_scanner::{
        CachePolicy, Freshness, HostKey, Scanner, SpaceInfo, StorageMode, space_info, unix_now,
    },
    layout::{
        MetricKind, TreeViewInput, ViewConfig, accounting_notes, breadcrumbs_json,
        build_preview_tiles, build_tree_view, display_name, format_volume,
    },
    moonframe_core::Data,
    moonframe_providers::{Handle, Native, to_json},
    serde_json::{Value, json},
    std::{
        collections::BTreeSet,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
};

/// How often the count of a scan is told while an earlier map still shows:
/// each telling carries the whole map, which has not changed.
const COUNT_EVERY: Duration = Duration::from_secs(1);

/// Build a native `diskmap` provider for Moonframe's provider registry.
pub fn native() -> Box<dyn Native> {
    Box::new(maps::Maps::new(None))
}

/// The same, in an app that can show a path in the system's file browser.
pub fn native_with_reveal(reveal: fn(&Path)) -> Box<dyn Native> {
    Box::new(maps::Maps::new(Some(reveal)))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    Scanning,
    Ready,
    Canceled,
    Error,
}

impl State {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Scanning => "scanning",
            Self::Ready => "ready",
            Self::Canceled => "canceled",
            Self::Error => "error",
        }
    }
}

struct ActiveScan {
    handle: ScanHandle,
    started: Instant,
    last_progress: ScanSnapshot,
    counted: Instant,
}

#[derive(Default)]
struct Provider {
    owners: BTreeSet<String>,
    storage_mode: Option<StorageMode>,
    scanner: Option<Scanner>,
    state: State,
    freshness: &'static str,
    // Preserve the browser's spelling (e.g. /tmp vs /private/tmp) for selection comparisons.
    requested_root: Option<PathBuf>,
    root: Option<PathBuf>,
    focus: Option<PathBuf>,
    /// Where to look once there is a tree to find it in.
    focus_later: Option<PathBuf>,
    tree: Option<Tree>,
    volume: Option<SpaceInfo>,
    active: Option<ActiveScan>,
    config: ViewConfig,
    scanned_at: Option<u64>,
    elapsed_ms: Option<u64>,
    scan_errors: u64,
    error_samples: Vec<String>,
    error: Option<String>,
}

impl Drop for Provider {
    fn drop(&mut self) {
        if let Some(active) = self.active.take() {
            active.handle.cancel();
        }
    }
}

impl Native for Provider {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.configure(host.settings());
        self.freshness = "idle";
        self.publish(host);
        Ok(())
    }

    fn tick(&mut self, host: &Handle) {
        if self.active.is_none() {
            return;
        }
        if self.poll_active() {
            self.settle_focus();
            self.publish(host);
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if !self.owners.is_empty() && !from.is_empty() && !self.owners.contains(from) {
            return;
        }
        let value = to_json(&message);
        if self.apply_message(&value) {
            self.publish(host);
        }
    }
}

impl Provider {
    fn configure(&mut self, settings: &Data) {
        if let Some(Data::List(list)) = settings.get("owners") {
            self.owners = list
                .iter()
                .filter_map(Data::as_str)
                .map(str::to_owned)
                .collect();
        }
        if settings.get("in_memory").and_then(Data::as_bool) == Some(true) {
            self.storage_mode = Some(StorageMode::InMemory);
        } else if let Some(path) = settings.get("cache_path").and_then(Data::as_str)
            && !path.is_empty()
        {
            self.storage_mode = Some(StorageMode::Persistent {
                path: PathBuf::from(path),
                strict: false,
            });
        }
    }

    fn ensure_scanner(&mut self) -> Result<&Scanner, String> {
        if self.scanner.is_none() {
            let mode = self
                .storage_mode
                .clone()
                .unwrap_or_else(default_storage_mode);
            let scanner = Scanner::new(mode, CachePolicy::default())
                .map_err(|err| format!("diskmap scanner unavailable: {err}"))?;
            self.scanner = Some(scanner);
        }
        self.scanner
            .as_ref()
            .ok_or_else(|| "diskmap scanner unavailable".to_owned())
    }

    fn apply_message(&mut self, msg: &Value) -> bool {
        if msg.as_str() == Some("close") || msg.get("close").and_then(Value::as_bool) == Some(true)
        {
            return self.close();
        }
        let Some(obj) = msg.as_object() else {
            return false;
        };
        let mut changed = false;

        if let Some(metric) = obj
            .get("metric")
            .and_then(Value::as_str)
            .and_then(MetricKind::parse)
            && metric != self.config.metric
        {
            self.config.metric = metric;
            self.reproject_tree();
            changed = true;
        }

        if let Some(depth) = obj.get("max_depth").and_then(Value::as_u64)
            && let Ok(depth) = u32::try_from(depth)
            && self.config.set_max_depth(depth)
        {
            changed = true;
        }

        if let Some(groups) = obj.get("groups").and_then(Value::as_bool)
            && groups != self.config.groups
        {
            self.config.groups = groups;
            changed = true;
        }

        if let Some(only) = obj.get("reclaimable").and_then(Value::as_bool)
            && only != self.config.reclaimable
        {
            self.config.reclaimable = only;
            changed = true;
        }

        if let Some(hidden) = obj.get("include_hidden").and_then(Value::as_bool)
            && hidden != self.config.include_hidden
        {
            self.config.include_hidden = hidden;
            self.reproject_tree();
            changed = true;
        }

        if let Some(vp) = obj.get("viewport").and_then(Value::as_object)
            && let (Some(w), Some(h)) = (
                vp.get("width").and_then(Value::as_f64),
                vp.get("height").and_then(Value::as_f64),
            )
            && self.config.set_viewport(w as f32, h as f32)
        {
            changed = true;
        }

        if obj.get("cancel").and_then(Value::as_bool) == Some(true) {
            if let Some(active) = self.active.take() {
                active.handle.cancel();
                self.state = if self.tree.is_some() {
                    State::Ready
                } else {
                    State::Canceled
                };
                self.freshness = if self.tree.is_some() {
                    "cached"
                } else {
                    "canceled"
                };
                changed = true;
            }
            return changed;
        }

        if obj.get("clear_cache").and_then(Value::as_bool) == Some(true) {
            if let Some(active) = self.active.take() {
                active.handle.cancel();
            }
            if let Some(scanner) = &self.scanner
                && let Err(err) = scanner.clear_cache()
            {
                self.error = Some(format!("clear cache failed: {err}"));
            }
            self.tree = None;
            self.scanned_at = None;
            self.elapsed_ms = None;
            self.state = State::Idle;
            self.freshness = "idle";
            return true;
        }

        if let Some(rescan) = obj.get("rescan") {
            let target = rescan
                .as_str()
                .map(PathBuf::from)
                .or_else(|| self.focus.clone())
                .or_else(|| self.root.clone());
            if let Some(path) = target {
                self.start_scan(path, true);
                // With `focus`, it goes back there once that is measured.
                self.focus_later = obj.get("focus").and_then(Value::as_str).map(PathBuf::from);
                self.settle_focus();
                return true;
            }
        }

        // A browser selection defines a new root, even inside the previous tree.
        // Only navigation within the map should retain the old breadcrumbs.
        if let Some(path) = obj.get("scan").and_then(Value::as_str) {
            self.start_scan(PathBuf::from(path), false);
            return true;
        }
        if let Some(path) = obj.get("focus").and_then(Value::as_str) {
            self.open_or_focus(PathBuf::from(path));
            return true;
        }

        changed
    }

    fn close(&mut self) -> bool {
        if let Some(active) = self.active.take() {
            active.handle.cancel();
        }
        let was_active = self.state != State::Idle || self.root.is_some() || self.focus.is_some();
        self.state = State::Idle;
        self.freshness = "idle";
        self.focus = None;
        self.error = None;
        was_active
    }

    fn open_or_focus(&mut self, raw_path: PathBuf) {
        let Some(canonical) = validate_dir(&raw_path) else {
            self.error = Some(format!("Not a readable folder: {}", raw_path.display()));
            self.state = State::Error;
            // A map that still shows is as fresh as it was.
            if self.tree.is_none() {
                self.freshness = "error";
            }
            return;
        };

        // Fast path: focusing inside the already-scanned root needs zero disk I/O.
        if let (Some(root), Some(tree)) = (&self.root, &self.tree)
            && canonical.starts_with(root)
            && layout::resolve_crumbs(tree, root, &canonical).is_some()
        {
            self.focus = Some(canonical.clone());
            self.error = None;
            if self.state == State::Error {
                self.state = if self.active.is_some() {
                    State::Scanning
                } else {
                    State::Ready
                };
            }
            if let Some(active) = &self.active {
                active.handle.prioritize(&canonical);
            }
            return;
        }

        self.start_scan(canonical, false);
    }

    /// Goes back to the folder looked at before, once it is known to be there.
    fn settle_focus(&mut self) {
        let (Some(root), Some(tree)) = (&self.root, &self.tree) else {
            return;
        };
        if let Some(focus) = self.focus_later.take()
            && layout::resolve_crumbs(tree, root, &focus).is_some()
        {
            self.focus = Some(focus);
        }
    }

    fn start_scan(&mut self, raw_path: PathBuf, force_refresh: bool) {
        if let Some(active) = self.active.take() {
            active.handle.cancel();
        }
        // Measuring the same folder again keeps what was known until it is done,
        // or for good when it is stopped.
        let known = (
            self.tree.take(),
            self.scanned_at.take(),
            std::mem::take(&mut self.scan_errors),
            std::mem::take(&mut self.error_samples),
        );
        self.focus_later = None;
        self.elapsed_ms = None;
        let Some(canonical) = validate_dir(&raw_path) else {
            self.requested_root = None;
            self.root = None;
            self.focus = None;
            self.volume = None;
            self.error = Some(format!("Not a readable folder: {}", raw_path.display()));
            self.state = State::Error;
            self.freshness = "error";
            return;
        };

        self.error = None;
        if force_refresh && self.root.as_ref() == Some(&canonical) {
            (
                self.tree,
                self.scanned_at,
                self.scan_errors,
                self.error_samples,
            ) = known;
        }
        if !force_refresh || self.root.as_ref() != Some(&canonical) {
            self.requested_root = Some(raw_path);
        }
        self.root = Some(canonical.clone());
        self.focus = Some(canonical.clone());
        self.volume = space_info(&canonical).ok();

        let options = ScanOptions {
            apparent_size: self.config.metric.apparent_size(),
            follow_links: false,
            include_hidden: self.config.include_hidden,
            one_filesystem: true,
            max_depth: None,
            dedup_hardlinks: true,
            metric: self.config.metric.disktree_metric(),
            threads: None,
        };
        let policy = CachePolicy {
            force_refresh,
            ..CachePolicy::default()
        };

        let handle = match self.ensure_scanner() {
            Ok(scanner) => {
                if force_refresh {
                    let _ = scanner.invalidate(&HostKey::Local, std::slice::from_ref(&canonical));
                }
                match ScanHandle::spawn_session(scanner, canonical.clone(), options, policy) {
                    Ok(handle) => handle,
                    Err(_) => ScanHandle::spawn(canonical, options),
                }
            },
            Err(err) => {
                self.error = Some(err);
                ScanHandle::spawn(canonical, options)
            },
        };

        self.state = State::Scanning;
        self.freshness = "scanning";
        self.active = Some(ActiveScan {
            handle,
            started: Instant::now(),
            last_progress: ScanSnapshot::default(),
            counted: Instant::now(),
        });

        // Drain any immediate cached snapshot so warm cache hits appear right away.
        self.poll_active();
    }

    fn reproject_tree(&mut self) {
        if let Some(tree) = &mut self.tree {
            tree.reproject(
                self.config.metric.apparent_size(),
                self.config.include_hidden,
                true,
                self.config.metric.disktree_metric(),
            );
        }
    }

    fn poll_active(&mut self) -> bool {
        let mut changed = false;
        let mut done = false;

        loop {
            let update = self
                .active
                .as_ref()
                .and_then(|active| active.handle.poll_update());
            let Some(update) = update else {
                break;
            };
            // Only a tree or an end is news: a scan says which folder it is in
            // many times a second.
            changed |= !matches!(
                update,
                ScanUpdate::SubtreeUpdating { .. } | ScanUpdate::SubtreeRefreshed { .. }
            );
            match update {
                ScanUpdate::Cached {
                    mut tree,
                    freshness,
                } => {
                    tree.reproject(
                        self.config.metric.apparent_size(),
                        self.config.include_hidden,
                        true,
                        self.config.metric.disktree_metric(),
                    );
                    self.tree = Some(tree);
                    match freshness {
                        Freshness::Fresh { newest_at, .. } => {
                            self.scanned_at = Some(newest_at);
                            self.freshness = "fresh";
                            self.state = State::Ready;
                            self.elapsed_ms = self.active.as_ref().map(|a| {
                                u64::try_from(a.started.elapsed().as_millis()).unwrap_or(u64::MAX)
                            });
                            done = true;
                        },
                        Freshness::Stale { newest_at, .. } => {
                            self.scanned_at = Some(newest_at);
                            self.freshness = "stale";
                            self.state = State::Scanning;
                        },
                        Freshness::Partial { newest_at, .. } => {
                            self.scanned_at = newest_at;
                            self.freshness = "updating";
                            self.state = State::Scanning;
                        },
                        Freshness::Live { scanned_at } => {
                            self.scanned_at = Some(scanned_at);
                            self.freshness = "live";
                            self.state = State::Ready;
                            done = true;
                        },
                    }
                },
                ScanUpdate::SubtreeUpdating { .. } => {
                    self.freshness = "updating";
                },
                ScanUpdate::SubtreeRefreshed { .. } => {
                    self.freshness = "updating";
                },
                ScanUpdate::Live { mut tree } => {
                    tree.reproject(
                        self.config.metric.apparent_size(),
                        self.config.include_hidden,
                        true,
                        self.config.metric.disktree_metric(),
                    );
                    if let Some(active) = &self.active {
                        let snap = active.handle.progress.snapshot();
                        self.scan_errors = snap.errors;
                        self.error_samples = snap.messages;
                        self.elapsed_ms = Some(
                            u64::try_from(active.started.elapsed().as_millis()).unwrap_or(u64::MAX),
                        );
                    }
                    self.tree = Some(tree);
                    self.error = None;
                    self.scanned_at = Some(unix_now());
                    self.freshness = "live";
                    self.state = State::Ready;
                    if let Some(root) = &self.root {
                        self.volume = space_info(root).ok();
                    }
                    // Keep `self.active` alive until `ScanUpdate::Finished` so
                    // `disktree-scanner` finishes committing shards to `redb`.
                },
                ScanUpdate::Error(err) => {
                    self.error = Some(err.to_string());
                    self.state = if self.tree.is_some() {
                        State::Ready
                    } else {
                        State::Error
                    };
                    self.freshness = "error";
                    done = true;
                },
                ScanUpdate::Finished => {
                    if let Some(active) = &self.active {
                        let snap = active.handle.progress.snapshot();
                        self.scan_errors = snap.errors;
                        self.error_samples = snap.messages;
                        if self.elapsed_ms.is_none() {
                            self.elapsed_ms = Some(
                                u64::try_from(active.started.elapsed().as_millis())
                                    .unwrap_or(u64::MAX),
                            );
                        }
                    }
                    if self.state == State::Scanning {
                        self.state = if self.tree.is_some() {
                            State::Ready
                        } else {
                            State::Idle
                        };
                    }
                    done = true;
                },
            }
            if done {
                break;
            }
        }

        if done {
            self.active = None;
            return changed;
        }

        if let Some(active) = &mut self.active
            && self.state == State::Scanning
            && (self.tree.is_none() || active.counted.elapsed() >= COUNT_EVERY)
        {
            active.counted = Instant::now();
            let snap = active.handle.progress.snapshot();
            if snap.files != active.last_progress.files
                || snap.dirs != active.last_progress.dirs
                || snap.bytes != active.last_progress.bytes
                || snap.errors != active.last_progress.errors
            {
                active.last_progress = snap;
                changed = true;
            }
        }

        changed
    }

    fn snapshot_json(&self) -> Value {
        let now_unix = i64::try_from(unix_now()).unwrap_or(0);
        let root_str = self
            .root
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let root_name = self.root.as_deref().map(display_name).unwrap_or_default();

        let (focus_path, total, tiles, nodes, other, findings) =
            if let (Some(tree), Some(root)) = (&self.tree, &self.root) {
                let target_focus = self.focus.as_deref().unwrap_or(root.as_path());
                let view = build_tree_view(TreeViewInput {
                    tree,
                    root,
                    focus: target_focus,
                    config: self.config,
                    now_unix,
                });
                (
                    Some(view.focus),
                    view.total,
                    view.tiles,
                    view.nodes,
                    view.other,
                    view.findings,
                )
            } else if let Some(active) = &self.active {
                let preview = active.handle.progress.preview();
                let preview_tiles = build_preview_tiles(&preview, self.config);
                (
                    self.focus.clone(),
                    Value::Null,
                    preview_tiles,
                    Vec::new(),
                    Value::Null,
                    Vec::new(),
                )
            } else {
                (
                    self.focus.clone(),
                    Value::Null,
                    Vec::new(),
                    Vec::new(),
                    Value::Null,
                    Vec::new(),
                )
            };

        let breadcrumbs = match (&self.root, &focus_path) {
            (Some(root), Some(focus)) => breadcrumbs_json(root, focus),
            (Some(root), None) => breadcrumbs_json(root, root),
            _ => Vec::new(),
        };

        let progress = (self.state == State::Scanning)
            .then_some(self.active.as_ref())
            .flatten()
            .map(|active| {
                let snap = active.handle.progress.snapshot();
                let active_dir = active
                    .handle
                    .active_path()
                    .map(|p| p.to_string_lossy().into_owned());
                json!({
                    "files": snap.files,
                    "dirs": snap.dirs,
                    "bytes": snap.bytes,
                    "bytes_label": human_bytes(snap.bytes),
                    "errors": snap.errors,
                    "active_path": active_dir,
                })
            });

        let storage_mode = self
            .scanner
            .as_ref()
            .map(|scanner| format!("{:?}", scanner.active_mode()).to_ascii_lowercase());

        json!({
            "available": true,
            "state": self.state.as_str(),
            "freshness": self.freshness,
            "scanning": self.state == State::Scanning,
            "root": root_str,
            "requested_root": self.requested_root.as_deref().map(Path::to_string_lossy),
            "root_name": root_name,
            "focus": focus_path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            "metric": self.config.metric.as_str(),
            "max_depth": self.config.max_depth,
            "include_hidden": self.config.include_hidden,
            "viewport": {
                "width": f64::from(self.config.width),
                "height": f64::from(self.config.height),
            },
            "breadcrumbs": breadcrumbs,
            "total": total,
            "volume": format_volume(self.volume),
            "tiles": tiles,
            "nodes": nodes,
            "other": other,
            "findings": findings,
            "progress": progress,
            "scanned_at": self.scanned_at,
            "scanned_label": self.scanned_at.and_then(moment),
            "elapsed_ms": self.elapsed_ms,
            "errors": self.scan_errors,
            "error_samples": self.error_samples,
            "storage_mode": storage_mode,
            "notes": accounting_notes(),
            "error": self.error,
        })
    }

    fn publish(&self, host: &Handle) {
        host.publish_json(&self.snapshot_json());
    }
}

fn validate_dir(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return None;
    }
    Some(path.canonicalize().unwrap_or_else(|_| path.to_path_buf()))
}

/// "Dec 28 at 10:28", here: a date, as an age would be wrong by the time it is
/// read, and mods have no clock.
fn moment(unix: u64) -> Option<String> {
    let at = chrono::DateTime::from_timestamp(i64::try_from(unix).ok()?, 0)?;
    let here = at.with_timezone(&chrono::Local);
    Some(here.format("%b %-d at %H:%M").to_string())
}

fn default_storage_mode() -> StorageMode {
    if let Some(custom) = std::env::var_os("MOONFRAME_DISKMAP_CACHE")
        && !custom.is_empty()
    {
        return StorageMode::Persistent {
            path: PathBuf::from(custom),
            strict: false,
        };
    }
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")));
    match base {
        Some(dir) => StorageMode::Persistent {
            path: dir.join("moonframe").join("diskmap-cache.redb"),
            strict: false,
        },
        None => StorageMode::InMemory,
    }
}
