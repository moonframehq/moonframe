//! Directory navigation uses immutable filtered rows, including the expanded
//! children visible in List. No row conversion on the UI thread to find a name.
use {
    crate::{
        Provider,
        dir::{Entry, expand_path},
        identity::{Anchor, locate},
        listing::Rows,
        workers::Transfer,
    },
    moonframe_core::{Data, ListSource, SharedList},
    serde_json::Value,
    std::{
        collections::BTreeSet,
        fs,
        path::{Path, PathBuf},
        sync::Arc,
        time::{Duration, Instant},
    },
};

/// Folder preferences use the displayed path as a string key. Match the
/// spelling produced by read_dir even for typed paths with mixed or trailing
/// separators. Keep symlinks and parent components intact.
pub(crate) fn folder_path(raw: &str, home: &Path) -> PathBuf {
    expand_path(raw, home).components().collect()
}

#[derive(Default)]
pub(crate) struct Navigation {
    pub expanded: Vec<PathBuf>,
    tree: Option<Arc<Tree>>,
    typed: String,
    last: Option<(u64, Instant)>,
    pub jump: Option<Data>,
    pub suggestions: Option<Data>,
    pub hover: Option<Data>,
    deadline: Option<Instant>,
    sequence: i64,
}

#[derive(Debug)]
pub(crate) struct Tree {
    revision: u64,
    sources: Vec<(PathBuf, Option<Arc<Rows>>)>,
    // directory slot, row within it, depth, expanded
    order: Vec<(usize, usize, usize, bool)>,
}

impl Tree {
    fn append(&mut self, slot: usize, depth: usize) {
        let Some(rows) = self.sources[slot].1.clone() else {
            return;
        };
        for i in 0..rows.len() {
            let Some(e) = rows.entry(i) else {
                continue;
            };
            let child = if e.dir && !e.symlink {
                self.sources
                    .iter()
                    .position(|(p, _)| p == Path::new(&e.path))
            } else {
                None
            };
            self.order.push((slot, i, depth, child.is_some()));
            if let Some(child) = child {
                self.append(child, depth + 1);
            }
        }
    }

    pub(crate) fn locate(&self, anchor: &Anchor) -> Option<usize> {
        locate((0..self.order.len()).filter_map(|i| self.entry(i)), anchor)
    }

    pub(crate) fn loading(&self) -> bool {
        self.sources.iter().any(|(_, rows)| rows.is_none())
    }

    fn entry(&self, i: usize) -> Option<&Entry> {
        let &(slot, index, ..) = self.order.get(i)?;
        self.sources.get(slot)?.1.as_ref()?.entry(index)
    }
}

impl ListSource for Tree {
    fn len(&self) -> usize {
        self.order.len()
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    #[cfg(all(feature = "desktop", unix))]
    fn field(&self, i: usize, key: &str) -> Option<Data> {
        // Resolve private offer fields through the exact source and filtered
        // index used by get(). Neither field belongs in the visible row.
        if matches!(key, "wav_revision" | "wav_source") {
            let &(slot, index, ..) = self.order.get(i)?;
            let (dir, rows) = self.sources.get(slot)?;
            if key == "wav_source" {
                return Some(dir.to_str().map_or(Data::Nil, Data::from));
            }
            return rows.as_ref()?.field(index, key);
        }
        self.get(i)?.get(key).cloned()
    }

    fn get(&self, i: usize) -> Option<Data> {
        let mut row = self.entry(i)?.row();
        let &(_, _, depth, expanded) = self.order.get(i)?;
        if let Data::Map(fields) = &mut row {
            fields.insert("depth".into(), (depth as i64).into());
            fields.insert("expanded".into(), expanded.into());
        }
        Some(row)
    }
}

impl Provider {
    pub(crate) fn visible_source(&self, path: &Path) -> bool {
        path.parent().is_some_and(|parent| {
            parent == self.active || self.navigation.expanded.iter().any(|p| p == parent)
        })
    }

    pub(crate) fn tree_view(&mut self, root: &mut Data) {
        let nav = &mut self.navigation;
        if nav.expanded.is_empty() || !self.query.is_empty() {
            nav.tree = None;
            return;
        }
        let Data::Map(fields) = root else {
            return;
        };
        if !fields.contains_key("entries") {
            return;
        }
        let sources: Vec<_> = std::iter::once(&self.active)
            .chain(nav.expanded.iter())
            .map(|p| (p.clone(), self.cache.current(p)))
            .collect();
        let key = |pair: &(PathBuf, Option<Arc<Rows>>)| {
            (pair.0.clone(), pair.1.as_ref().map(|r| r.revision()))
        };
        if nav
            .tree
            .as_ref()
            .is_none_or(|tree| !tree.sources.iter().map(key).eq(sources.iter().map(key)))
        {
            nav.sequence += 1;
            let mut tree = Tree {
                revision: (1 << 48) + nav.sequence as u64,
                sources,
                order: Vec::new(),
            };
            tree.append(0, 0);
            nav.tree = Some(Arc::new(tree));
        }
        if let Some(tree) = &nav.tree {
            if tree.loading() {
                fields.insert("partial".into(), true.into());
            }
            fields.insert("revision".into(), (tree.revision as i64).into());
            fields.insert("total".into(), (tree.len() as i64).into());
            fields.remove("slots");
            fields.insert(
                "entries".into(),
                Data::VirtualList(SharedList::new(tree.clone())),
            );
        }
    }

    pub(crate) fn expand_rows(&mut self, paths: &Value) -> Result<(), String> {
        let mut expanded = Vec::new();
        // Luau serializes an empty table as an empty map.
        if paths.as_object().is_some_and(|m| m.is_empty()) {
            self.navigation.expanded.clear();
            return Ok(());
        }
        for item in paths
            .as_array()
            .ok_or("Expected expanded folders")?
            .iter()
            .take(32)
        {
            let path = PathBuf::from(item.as_str().ok_or("Invalid folder")?);
            if path
                .parent()
                .is_some_and(|p| p == self.active || expanded.iter().any(|d: &PathBuf| d == p))
                && !expanded.contains(&path)
                && path.symlink_metadata().is_ok_and(|m| m.is_dir())
            {
                expanded.push(path);
            }
        }
        self.navigation.expanded = expanded;
        Ok(())
    }

    pub(crate) fn type_select(&mut self, msg: &Value) -> bool {
        let Some(text) = msg["text"].as_str().filter(|s| s.chars().count() == 1) else {
            return false;
        };
        let Some(rows) = self.cache.current(&self.active) else {
            return false;
        };
        let nav = &mut self.navigation;
        let tree = nav.tree.as_ref();
        let revision = tree.map_or_else(|| rows.revision(), |t| t.revision());
        if msg["revision"].as_u64() != Some(revision) {
            return false;
        }
        let len = tree.map_or_else(|| rows.len(), |t| t.len());
        let now = Instant::now();
        if nav.last.is_none_or(|(rev, t)| {
            rev != revision || now.duration_since(t) > Duration::from_millis(850)
        }) {
            nav.typed.clear();
        }
        nav.last = Some((revision, now));
        let lower = text.to_lowercase();
        let again = nav.typed == lower;
        if !again && nav.typed.len() < 256 {
            nav.typed.push_str(&lower);
        }
        let start = if again {
            (msg["index"].as_u64().unwrap_or_default() as usize).min(len)
        } else {
            0
        };
        let found = (0..len).map(|i| (i + start) % len).find(|&i| {
            let entry = match tree {
                Some(t) => t.entry(i),
                None => rows.entry(i),
            };
            entry.is_some_and(|e| e.folded.starts_with(&nav.typed))
        });
        let Some(index) = found else {
            return false;
        };
        nav.sequence += 1;
        nav.jump = Some(Data::map([
            ("id", nav.sequence.into()),
            ("revision", (revision as i64).into()),
            ("index", ((index + 1) as i64).into()),
        ]));
        true
    }

    pub(crate) fn hover_folder(&mut self, msg: &Value) -> bool {
        let nav = &mut self.navigation;
        nav.deadline = None;
        nav.hover = None;
        let Some(dest) = msg["path"].as_str().map(PathBuf::from) else {
            return true;
        };
        if !dest.is_absolute() || !dest.is_dir() {
            return true;
        }
        let sources = crate::path_list(msg.get("sources"), &self.home);
        if sources.iter().any(|s| dest.starts_with(s)) {
            return true;
        }
        let copy = msg["copy"] == true
            || sources.is_empty()
            || matches!(
                Transfer::for_drop(sources, dest.clone()),
                Transfer::Copy(..)
            );
        nav.sequence += 1;
        nav.hover = Some(Data::map([
            ("id", nav.sequence.into()),
            ("path", dest.to_string_lossy().into_owned().into()),
            (
                "action",
                if copy {
                    "Copy".into()
                } else {
                    "Move".into()
                },
            ),
        ]));
        if dest != self.active {
            nav.deadline = Some(Instant::now() + Duration::from_millis(650));
        }
        true
    }
}

impl Navigation {
    pub fn tree(&self) -> Option<&Tree> {
        self.tree.as_deref()
    }

    pub fn waiting(&self) -> Option<Duration> {
        self.deadline
            .map(|t| t.saturating_duration_since(Instant::now()))
    }

    pub fn spring(&mut self) {
        self.deadline = None;
        if let Some(Data::Map(hover)) = self.hover.as_mut() {
            hover.insert("open".into(), true.into());
        }
    }
}

pub(crate) fn suggest(text: &str, home: &Path, active: &Path) -> Data {
    let path = active.join(expand_path(text, home));
    let (parent, prefix) = if text.ends_with('/') || text == "~" {
        (path.as_path(), String::new())
    } else {
        (
            path.parent().unwrap_or(active),
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase(),
        )
    };
    let mut results = BTreeSet::new();
    if !text.is_empty()
        && let Ok(entries) = fs::read_dir(parent)
    {
        for item in entries.flatten() {
            let Some(name) = item.file_name().to_str().map(str::to_lowercase) else {
                continue;
            };
            if name.starts_with(&prefix)
                && (!name.starts_with('.') || prefix.starts_with('.'))
                && item.file_type().is_ok_and(|t| t.is_dir())
            {
                results.insert((name, item.path()));
                if results.len() > 6 {
                    results.pop_last();
                }
            }
        }
    }
    Data::map([
        ("text", text.to_owned().into()),
        (
            "items",
            Data::List(
                results
                    .into_iter()
                    .map(|(_, p)| Data::from(format!("{}/", p.display())))
                    .collect(),
            ),
        ),
    ])
}

#[cfg(test)]
mod tests;
