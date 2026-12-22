//! Immutable directory snapshots. The provider sorts indices, never the shared
//! entries: old frames can finish using their own order without taking a lock.
// keep-sorted start
#[cfg(test)]
mod atlas;
#[cfg(test)]
mod bench;
// keep-sorted end

use {
    crate::{
        dir::{Entry, SortBy, compare},
        identity::{Anchor, locate},
    },
    moonframe_core::{Data, ListSource, SharedList},
    std::{
        collections::VecDeque,
        path::{Path, PathBuf},
        sync::Arc,
    },
};

#[derive(Debug)]
pub(super) struct Rows {
    entries: Arc<Vec<Entry>>,
    indices: Arc<Vec<usize>>,
    // Generation of the backing entry vector, not the filter/sort revision.
    snapshot: u64,
    #[cfg(all(feature = "desktop", unix))]
    partial: bool,
    revision: u64,
}

impl Rows {
    /// Both native projections and Luau rows resolve the very same filtered
    /// permutation. A slot is an identity only within its snapshot, never an
    /// authorization to fetch entries excluded by the current projection.
    pub(super) fn entry(&self, index: usize) -> Option<&Entry> {
        self.indices.get(index).map(|&slot| &self.entries[slot])
    }

    pub(super) fn locate(&self, anchor: &Anchor) -> Option<usize> {
        locate(self.indices.iter().map(|&slot| &self.entries[slot]), anchor)
    }
}

impl ListSource for Rows {
    fn len(&self) -> usize {
        self.indices.len()
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    #[cfg(all(feature = "desktop", unix))]
    fn field(&self, index: usize, key: &str) -> Option<Data> {
        // Only materialize the version on a native request for one row.
        if key == "wav_revision" {
            // A tree can contain a still-loading child of a complete root.
            if self.partial {
                return None;
            }
            return Some(self.entry(index)?.stamp.as_ref()?.version().into());
        }
        if key == "wav_source" {
            return None; // Flat listings always use the active directory.
        }
        self.get(index)?.get(key).cloned()
    }

    fn get(&self, index: usize) -> Option<Data> {
        Some(self.entry(index)?.row())
    }
}

/// Lazy one-based slots for spatial consumers. Ordinary List rows pay no
/// per-row map or string allocation for spatial identity.
#[derive(Debug)]
struct Slots(Arc<Rows>);

impl ListSource for Slots {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn revision(&self) -> u64 {
        self.0.revision
    }

    fn get(&self, index: usize) -> Option<Data> {
        Some((*self.0.indices.get(index)? as i64 + 1).into())
    }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Options {
    pub sort: SortBy,
    pub descending: bool,
    pub show_hidden: bool,
    pub query: String,
}

/// Every entry in display order.
pub(super) fn arrange(entries: &[Entry], sort: SortBy, descending: bool) -> Vec<usize> {
    let mut order: Vec<_> = (0..entries.len()).collect();
    order.sort_unstable_by(|&a, &b| compare(&entries[a], &entries[b], sort));
    if descending {
        order.reverse();
    }
    order
}

/// The part of `order` that a filter keeps.
pub(super) fn keep(entries: &[Entry], order: &[usize], hidden: bool, query: &str) -> Vec<usize> {
    let needle = query.to_lowercase();
    order
        .iter()
        .copied()
        .filter(|&i| {
            let e = &entries[i];
            (hidden || !e.hidden) && e.folded.contains(&needle)
        })
        .collect()
}

struct Directory {
    path: PathBuf,
    entries: Arc<Vec<Entry>>,
    error: Option<String>,
    partial: bool,
    order: Arc<Vec<usize>>,
    view: Option<View>,
}

struct View {
    options: Options,
    rows: Arc<Rows>,
    data: Data,
}

#[derive(Default)]
pub(super) struct Cache {
    recent: VecDeque<Directory>,
    revision: u64,
}

impl Cache {
    pub(crate) fn current(&self, path: &Path) -> Option<Arc<Rows>> {
        self.recent
            .iter()
            .find(|dir| dir.path == path)?
            .view
            .as_ref()
            .map(|v| v.rows.clone())
    }

    // Only complete snapshots can supply metadata to external consumers.
    pub fn raw(&self, path: &Path) -> Option<(Arc<Vec<Entry>>, Option<String>)> {
        let dir = self.recent.iter().find(|d| d.path == path && !d.partial)?;
        Some((dir.entries.clone(), dir.error.clone()))
    }

    pub fn store(&mut self, path: PathBuf, result: Result<Vec<Entry>, String>) -> bool {
        let (entries, error) = match result {
            Ok(rows) => (rows, None),
            Err(e) => (Vec::new(), Some(e)),
        };
        if let Some(pos) = self.recent.iter().position(|d| d.path == path) {
            let old = &self.recent[pos];
            if !old.partial && old.entries.as_ref() == &entries && old.error == error {
                return false;
            }
            self.recent.remove(pos);
        }
        self.recent.push_front(Directory {
            path,
            entries: Arc::new(entries),
            error,
            partial: false,
            order: Arc::default(),
            view: None,
        });
        true
    }

    /// Provisional rows of a scan in progress. A complete listing already on
    /// screen is kept until the final one replaces it.
    pub fn store_partial(&mut self, path: PathBuf, entries: Vec<Entry>) -> bool {
        if self.recent.iter().any(|d| d.path == path && !d.partial) {
            return false;
        }
        self.recent.retain(|d| d.path != path);
        self.recent.push_front(Directory {
            path,
            entries: Arc::new(entries),
            error: None,
            partial: true,
            order: Arc::default(),
            view: None,
        });
        true
    }

    // Never evict an on-screen Miller column. Bound both the number and the
    // cumulative size of inactive listings, including empty directories.
    pub fn retain(&mut self, visible: &[PathBuf]) {
        let mut left = 100_000usize;
        let mut slots = 12usize;
        self.recent.retain(|d| {
            if visible.contains(&d.path) {
                return true;
            }
            if d.error.is_some() || slots == 0 || d.entries.len() > left {
                return false;
            }
            slots -= 1;
            left -= d.entries.len();
            true
        });
    }

    /// Revisions are unique within this provider. Reject a superseded view
    /// even when the caller still holds its immutable published directory.
    pub(super) fn projection(&self, revision: u64) -> Option<&Rows> {
        self.recent
            .iter()
            .filter_map(|d| d.view.as_ref())
            .find_map(|v| (v.rows.revision == revision).then_some(v.rows.as_ref()))
    }

    pub fn view(&mut self, path: &Path, options: &Options) -> Option<Data> {
        let pos = self.recent.iter().position(|d| d.path == path)?;
        if pos != 0 {
            let dir = self.recent.remove(pos)?;
            self.recent.push_front(dir);
        }
        let d = self.recent.front_mut()?;
        if let Some(view) = &d.view
            && &view.options == options
        {
            return Some(view.data.clone());
        }
        if d.view.as_ref().is_none_or(|v| {
            v.options.sort != options.sort || v.options.descending != options.descending
        }) {
            d.order = Arc::new(arrange(&d.entries, options.sort, options.descending));
        }
        let indices = if options.show_hidden && options.query.is_empty() {
            d.order.clone()
        } else {
            Arc::new(keep(
                &d.entries,
                &d.order,
                options.show_hidden,
                &options.query,
            ))
        };
        self.revision += 1;
        let rows = Arc::new(Rows {
            entries: d.entries.clone(),
            indices,
            snapshot: d.view.as_ref().map_or(self.revision, |v| v.rows.snapshot),
            #[cfg(all(feature = "desktop", unix))]
            partial: d.partial,
            revision: self.revision,
        });
        let data = Data::map([
            ("path", path.to_string_lossy().into_owned().into()),
            ("error", d.error.clone().map_or(Data::Nil, Data::String)),
            ("partial", d.partial.into()),
            ("total", (rows.len() as i64).into()),
            ("revision", (self.revision as i64).into()),
            ("snapshot", (rows.snapshot as i64).into()),
            (
                "slots",
                Data::VirtualList(SharedList::new(Arc::new(Slots(rows.clone())))),
            ),
            ("entries", Data::VirtualList(SharedList::new(rows.clone()))),
        ]);
        d.view = Some(View {
            options: options.clone(),
            rows,
            data: data.clone(),
        });
        Some(data)
    }
}
