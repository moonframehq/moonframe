//! Translates `disktree-core` trees, squarified treemap layouts, directory
//! classifications, insights and volume capacity into Moonframe JSON snapshots.

use {
    disktree_core::{
        classify::{Category, Reclaim},
        insights::{Finding, worth_a_look},
        path_style::PathStyle,
        scan_preview::Preview,
        size::{human_bytes, share},
        tree::{Metric, Node, Tree, path_of},
        treemap::{LayoutOptions, Rect, TileKind, layout, squarify},
    },
    disktree_scanner::SpaceInfo,
    serde_json::{Value, json},
    std::path::{Component, Path, PathBuf},
};

/// Maximum direct children included in the sorted table view before folding the
/// remainder into `other`.
const MAX_TABLE_NODES: usize = 96;
/// Maximum tiles kept per directory during treemap layout.
const MAX_TREEMAP_CHILDREN: usize = 48;
/// The same while the folders at the top stand apart, which takes more room.
const MAX_GROUP_CHILDREN: usize = 24;
/// Maximum reclaimable findings returned from `disktree_core::insights`.
const MAX_FINDINGS: usize = 6;

const ACCOUNTING_NOTE: &str = "Sizes are allocated bytes (logical sizes alongside). Hard links are counted once. Cloud-only files are not downloaded. Reclaimable space is an estimate: APFS clones, snapshots and sparse files can make freeing less or more.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MetricKind {
    #[default]
    Allocated,
    Apparent,
    Files,
}

impl MetricKind {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "allocated" | "disk" | "bytes" => Some(Self::Allocated),
            "apparent" | "logical" => Some(Self::Apparent),
            "files" | "items" | "count" => Some(Self::Files),
            _ => None,
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Allocated => "allocated",
            Self::Apparent => "apparent",
            Self::Files => "files",
        }
    }

    pub(crate) const fn apparent_size(self) -> bool {
        matches!(self, Self::Apparent)
    }

    pub(crate) const fn disktree_metric(self) -> Metric {
        match self {
            Self::Allocated | Self::Apparent => Metric::Bytes,
            Self::Files => Metric::Files,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ViewConfig {
    pub(crate) metric: MetricKind,
    pub(crate) max_depth: u32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) include_hidden: bool,
    /// The folders at the top stand apart, each under its own name.
    pub(crate) groups: bool,
    /// Findings are only what can be had again: not agents' worktrees nor old
    /// experiments, which may hold work kept nowhere else.
    pub(crate) reclaimable: bool,
}

impl Default for ViewConfig {
    fn default() -> Self {
        Self {
            metric: MetricKind::Allocated,
            max_depth: 2,
            width: 340.0,
            height: 240.0,
            include_hidden: true,
            groups: false,
            reclaimable: false,
        }
    }
}

impl ViewConfig {
    fn layout_options(self) -> LayoutOptions {
        if self.groups {
            return LayoutOptions {
                max_depth: self.max_depth,
                padding: 2.0,
                padding_outer: 5.0,
                min_tile: 10.0,
                max_children: MAX_GROUP_CHILDREN,
                header: 24.0,
                header_inner: 16.0,
            };
        }
        LayoutOptions {
            max_depth: self.max_depth,
            padding: 1.5,
            padding_outer: 2.5,
            min_tile: 6.0,
            max_children: MAX_TREEMAP_CHILDREN,
            header: 18.0,
            header_inner: 14.0,
        }
    }

    pub(crate) fn set_max_depth(&mut self, depth: u32) -> bool {
        let clamped = depth.clamp(1, 3);
        if clamped == self.max_depth {
            return false;
        }
        self.max_depth = clamped;
        true
    }

    pub(crate) fn set_viewport(&mut self, width: f32, height: f32) -> bool {
        if !width.is_finite() || !height.is_finite() {
            return false;
        }
        let w = width.clamp(120.0, 2400.0);
        let h = height.clamp(120.0, 1600.0);
        if (w - self.width).abs() < 0.5 && (h - self.height).abs() < 0.5 {
            return false;
        }
        self.width = w;
        self.height = h;
        true
    }
}

/// Resolve `focus` relative to `root` inside `tree` into child-index crumbs.
/// Returns `None` if `focus` is outside `root` or no matching directory exists.
pub(crate) fn resolve_crumbs(tree: &Tree, root: &Path, focus: &Path) -> Option<Vec<usize>> {
    let rel = focus.strip_prefix(root).ok()?;
    let mut crumbs = Vec::new();
    let mut node = tree.root();
    for component in rel.components() {
        let Component::Normal(segment) = component else {
            continue;
        };
        let name = segment.to_string_lossy();
        let (index, child) = node
            .child_entries()
            .enumerate()
            .find(|(_, entry)| entry.name() == name.as_ref())?;
        crumbs.push(index);
        node = child.node();
    }
    Some(crumbs)
}

pub(crate) fn category_key(category: Category) -> &'static str {
    match category {
        Category::Code => "code",
        Category::AgentScratch => "agent_scratch",
        Category::Toolchain => "toolchain",
        Category::Synced => "synced",
        Category::Git => "git",
        Category::Media => "media",
        Category::Documents => "documents",
        Category::Cache => "cache",
        Category::Other => "other",
    }
}

fn reclaim_key(reclaim: Reclaim) -> &'static str {
    match reclaim {
        Reclaim::Regenerable => "regenerable",
        Reclaim::SyncHistory => "sync_history",
        Reclaim::PackageStore => "package_store",
        Reclaim::BuildOutput => "build_output",
        Reclaim::Reinstallable => "reinstallable",
        Reclaim::SandboxLayers => "sandbox_layers",
        Reclaim::Snapshots => "snapshots",
        Reclaim::Trash => "trash",
        Reclaim::Temporary => "temporary",
    }
}

pub(crate) fn format_volume(info: Option<SpaceInfo>) -> Value {
    let Some(info) = info else {
        return Value::Null;
    };
    let (headline_bytes, headline_kind) = info.headline();
    let purgeable = info.purgeable();
    json!({
        "total": info.total,
        "free": info.free,
        "available": info.available,
        "important_available": info.important_available,
        "purgeable": purgeable,
        "headline": headline_bytes,
        "headline_kind": headline_kind,
        "total_label": human_bytes(info.total),
        "free_label": human_bytes(info.free),
        "available_label": human_bytes(info.available),
        "headline_label": human_bytes(headline_bytes),
        "purgeable_label": human_bytes(purgeable),
        "used_fraction": f64::from(info.used_fraction()),
    })
}

pub(crate) fn breadcrumbs_json(root: &Path, focus: &Path) -> Vec<Value> {
    let mut crumbs = Vec::new();
    crumbs.push(json!({
        "name": display_name(root),
        "path": root.to_string_lossy(),
    }));
    if let Ok(rel) = focus.strip_prefix(root) {
        let mut acc = root.to_path_buf();
        for component in rel.components() {
            if let Component::Normal(segment) = component {
                acc.push(segment);
                crumbs.push(json!({
                    "name": segment.to_string_lossy(),
                    "path": acc.to_string_lossy(),
                }));
            }
        }
    }
    crumbs
}

pub(crate) fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

pub(crate) fn accounting_notes() -> Vec<&'static str> {
    vec![ACCOUNTING_NOTE]
}

fn node_sizes(node: Node<'_>) -> (u64, u64) {
    let arena = node.tree().arena().node(node.id());
    (
        arena.effective_allocated_bytes(),
        arena.effective_apparent_bytes(),
    )
}

pub(crate) struct TreeViewInput<'a> {
    pub(crate) tree: &'a Tree,
    pub(crate) root: &'a Path,
    pub(crate) focus: &'a Path,
    pub(crate) config: ViewConfig,
    pub(crate) now_unix: i64,
}

pub(crate) struct TreeViewOutput {
    pub(crate) focus: PathBuf,
    pub(crate) total: Value,
    pub(crate) tiles: Vec<Value>,
    pub(crate) nodes: Vec<Value>,
    pub(crate) other: Value,
    pub(crate) findings: Vec<Value>,
}

pub(crate) fn build_tree_view(input: TreeViewInput<'_>) -> TreeViewOutput {
    let (focus_crumbs, focus_path) = match resolve_crumbs(input.tree, input.root, input.focus) {
        Some(crumbs) => (crumbs, input.focus.to_path_buf()),
        None => (Vec::new(), input.root.to_path_buf()),
    };
    let focused = input
        .tree
        .resolve(&focus_crumbs)
        .unwrap_or_else(|| input.tree.root());
    let (total_alloc, total_apparent) = node_sizes(focused);
    let metric = input.config.metric.disktree_metric();
    let total_metric_val = focused.value(metric);

    let width = input.config.width;
    let height = input.config.height;
    let options = input.config.layout_options();
    // The row in `nodes`, from 1, a tile is in: what colors it.
    let group = |crumbs: &[usize]| crumbs.get(focus_crumbs.len()).map(|index| index + 1);
    let raw_tiles = layout(
        focused,
        &focus_crumbs,
        Rect::new(0.0, 0.0, width, height),
        metric,
        &options,
    );

    let style = PathStyle::Native;
    let tiles = raw_tiles
        .into_iter()
        .map(|tile| {
            let rect = tile.rect;
            let header = tile.header.map(|hdr| {
                json!({
                    "left": f64::from(hdr.x / width),
                    "top": f64::from(hdr.y / height),
                    "width": f64::from(hdr.w / width),
                    "height": f64::from(hdr.h / height),
                    "px_h": f64::from(hdr.h),
                })
            });
            match tile.kind {
                TileKind::Node { crumbs } => {
                    let Some(node) = input.tree.resolve(&crumbs) else {
                        return Value::Null;
                    };
                    let (allocated, apparent) = node_sizes(node);
                    let tile_path = path_of(input.root, input.tree.root(), &crumbs, style);
                    let category = node.category();
                    let reclaim = node.reclaim();
                    let value = node.value(metric);
                    json!({
                        "name": node.name(),
                        "path": tile_path.to_string_lossy(),
                        "dir": node.is_dir(),
                        "others": false,
                        "others_count": 0,
                        "group": group(&crumbs),
                        "depth": tile.depth,
                        "left": f64::from(rect.x / width),
                        "top": f64::from(rect.y / height),
                        "width": f64::from(rect.w / width),
                        "height": f64::from(rect.h / height),
                        "px_w": f64::from(rect.w),
                        "px_h": f64::from(rect.h),
                        "header": header,
                        "allocated": allocated,
                        "apparent": apparent,
                        "files": node.files(),
                        "dirs": node.dirs(),
                        "allocated_label": human_bytes(allocated),
                        "apparent_label": human_bytes(apparent),
                        "share": share(value, total_metric_val),
                        "category": category_key(category),
                        "category_label": category.label(),
                        "reclaimable": reclaim.is_some(),
                        "reclaim_kind": reclaim.map(reclaim_key),
                        "reclaim_reason": reclaim.map(Reclaim::label),
                        "read_error": node.read_error(),
                    })
                },
                TileKind::Others { crumbs, count } => {
                    let parent_path = path_of(input.root, input.tree.root(), &crumbs, style);
                    json!({
                        "name": format!("{count} smaller items"),
                        "path": "",
                        "parent": parent_path.to_string_lossy(),
                        "dir": false,
                        "others": true,
                        "others_count": count,
                        "group": group(&crumbs),
                        "depth": tile.depth,
                        "left": f64::from(rect.x / width),
                        "top": f64::from(rect.y / height),
                        "width": f64::from(rect.w / width),
                        "height": f64::from(rect.h / height),
                        "px_w": f64::from(rect.w),
                        "px_h": f64::from(rect.h),
                        "header": Value::Null,
                        "allocated": 0,
                        "apparent": 0,
                        "files": count,
                        "dirs": 0,
                        "allocated_label": "",
                        "apparent_label": "",
                        "share": f64::from((rect.area() / (width * height).max(1.0)) * 100.0),
                        "category": "other",
                        "category_label": "Other",
                        "reclaimable": false,
                        "reclaim_kind": Value::Null,
                        "reclaim_reason": Value::Null,
                        "read_error": false,
                    })
                },
            }
        })
        .filter(|value| !value.is_null())
        .collect();

    // Direct children ranked by active metric for the table view and keyboard stepping.
    let mut nodes = Vec::new();
    let mut rest_count: u64 = 0;
    let mut rest_alloc: u64 = 0;
    let mut rest_apparent: u64 = 0;
    let mut rest_files: u64 = 0;
    for (index, entry) in focused.child_entries().enumerate() {
        let child = entry.node();
        let (allocated, apparent) = node_sizes(child);
        if nodes.len() < MAX_TABLE_NODES {
            let mut crumbs = focus_crumbs.clone();
            crumbs.push(index);
            let child_path = path_of(input.root, input.tree.root(), &crumbs, style);
            let category = child.category();
            let reclaim = child.reclaim();
            let value = child.value(metric);
            nodes.push(json!({
                "name": child.name(),
                "path": child_path.to_string_lossy(),
                "dir": child.is_dir(),
                "allocated": allocated,
                "apparent": apparent,
                "files": child.files(),
                "dirs": child.dirs(),
                "items": child.files().saturating_add(u64::from(child.dirs())),
                "allocated_label": human_bytes(allocated),
                "apparent_label": human_bytes(apparent),
                "share": share(value, total_metric_val),
                "category": category_key(category),
                "category_label": category.label(),
                "reclaimable": reclaim.is_some(),
                "reclaim_kind": reclaim.map(reclaim_key),
                "reclaim_reason": reclaim.map(Reclaim::label),
                "read_error": child.read_error(),
            }));
        } else {
            rest_count = rest_count.saturating_add(1);
            rest_alloc = rest_alloc.saturating_add(allocated);
            rest_apparent = rest_apparent.saturating_add(apparent);
            rest_files = rest_files.saturating_add(child.files());
        }
    }
    let other = if rest_count > 0 {
        json!({
            "count": rest_count,
            "allocated": rest_alloc,
            "apparent": rest_apparent,
            "files": rest_files,
            "allocated_label": human_bytes(rest_alloc),
            "apparent_label": human_bytes(rest_apparent),
        })
    } else {
        Value::Null
    };

    // Left out before the largest are kept, or they would take their places.
    let only = input.config.reclaimable;
    let findings = worth_a_look(focused, input.now_unix, usize::MAX)
        .into_iter()
        .filter(|candidate| !only || matches!(candidate.finding, Finding::Reclaimable(_)))
        .take(MAX_FINDINGS)
        .filter_map(|candidate| {
            let node = focused.resolve(&candidate.crumbs)?;
            let finding_path = path_of(&focus_path, focused, &candidate.crumbs, style);
            let (kind, reason) = match candidate.finding {
                Finding::Reclaimable(reclaim) => (reclaim_key(reclaim), reclaim.label().to_owned()),
                Finding::Worktrees { count, oldest_days } => (
                    "worktrees",
                    format!("{count} worktrees (oldest {oldest_days}d)"),
                ),
                Finding::StaleExperiments { count } => (
                    "stale_experiments",
                    format!("{count} stale experiments (>30d)"),
                ),
            };
            Some(json!({
                "name": node.name(),
                "path": finding_path.to_string_lossy(),
                "bytes": candidate.bytes,
                "bytes_label": human_bytes(candidate.bytes),
                "kind": kind,
                "reason": reason,
            }))
        })
        .collect();

    let total = json!({
        "allocated": total_alloc,
        "apparent": total_apparent,
        "files": focused.files(),
        "dirs": focused.dirs(),
        "items": focused.files().saturating_add(u64::from(focused.dirs())),
        "allocated_label": human_bytes(total_alloc),
        "apparent_label": human_bytes(total_apparent),
    });

    TreeViewOutput {
        focus: focus_path,
        total,
        tiles,
        nodes,
        other,
        findings,
    }
}

/// Lay out a live, non-actionable squarified preview while a cold scan is
/// still running (before any cached or complete `Tree` exists).
pub(crate) fn build_preview_tiles(preview: &Preview, config: ViewConfig) -> Vec<Value> {
    let mut entries: Vec<_> = preview
        .entries
        .iter()
        .filter(|entry| entry.bytes > 0)
        .collect();
    if entries.is_empty() {
        return Vec::new();
    }
    entries.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    entries.truncate(MAX_TREEMAP_CHILDREN);
    let total: u64 = entries.iter().map(|entry| entry.bytes).sum();
    let values: Vec<f64> = entries.iter().map(|entry| entry.bytes as f64).collect();
    let rects = squarify(&values, Rect::new(0.0, 0.0, config.width, config.height));
    entries
        .into_iter()
        .zip(rects)
        .enumerate()
        .map(|(index, (entry, rect))| {
            let inset = rect.inset(if config.groups {
                2.0
            } else {
                1.5
            });
            json!({
                "name": entry.name,
                "path": "",
                "dir": true,
                "others": false,
                "others_count": 0,
                "group": index + 1,
                "depth": 0,
                "left": f64::from(inset.x / config.width),
                "top": f64::from(inset.y / config.height),
                "width": f64::from(inset.w / config.width),
                "height": f64::from(inset.h / config.height),
                "px_w": f64::from(inset.w),
                "px_h": f64::from(inset.h),
                "header": Value::Null,
                "allocated": entry.bytes,
                "apparent": entry.bytes,
                "files": entry.files,
                "dirs": 0,
                "allocated_label": human_bytes(entry.bytes),
                "apparent_label": human_bytes(entry.bytes),
                "share": share(entry.bytes, total),
                "category": "other",
                "category_label": "Scanning",
                "reclaimable": false,
                "reclaim_kind": Value::Null,
                "reclaim_reason": Value::Null,
                "read_error": false,
            })
        })
        .collect()
}
