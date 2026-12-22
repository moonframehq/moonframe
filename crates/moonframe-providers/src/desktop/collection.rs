//! Show a granted collection in an app's own virtual list.
//!
//! [`CollectionProvider`] is a native provider for one approved UI mod. It
//! publishes the total and a lazy `entries` list at once, and loads only the
//! pages the visible range needs. The selection is an object, not a row: each
//! snapshot holds its row for that same revision, or none.
use {
    crate::native::{Handle, Native},
    moonframe_core::{Data, ListSource, SharedList},
    moonframe_desktop::{
        CollectionAnchor, CollectionClient, CollectionHandle, CollectionItem, CollectionQuery,
        CollectionView, Error, MAX_COLLECTION_PAGE,
    },
    std::{
        collections::BTreeMap,
        sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
        thread,
    },
};

/// Enough for a tall window and the rows around it.
const MAX_LOADED_PAGES: u64 = 4;
const PAGE: u64 = MAX_COLLECTION_PAGE as u64;

/// Messages from the owner mod, rows counted from 1 as in Luau:
///
/// - `{ show = { first, last, revision } }` loads the pages around these rows;
/// - `{ select = row, revision }` or `{ select = false }` moves the selection;
/// - `{ reopen = true }` tries again after `state = "unavailable"`.
///
/// Publishes `{ state, code?, revision, total, entries, selected?, item?, lost }`.
/// A row that is not loaded yet is nil. `lost` says the selected object is
/// gone or was replaced. Send back the `revision` a row was drawn from: it
/// never repeats, also after a reopen, and an outdated one is ignored.
pub struct CollectionProvider {
    owner: String,
    model: Arc<Mutex<Model>>,
}

impl CollectionProvider {
    /// The client must already hold a grant for the query's scope.
    pub fn new(client: CollectionClient, query: CollectionQuery, owner: impl Into<String>) -> Self {
        Self {
            owner: owner.into(),
            model: Arc::new(Mutex::new(Model {
                client,
                query,
                open: None,
                revision: None,
                version: 0,
                total: 0,
                pages: Pages::new(),
                shown: (0, 0),
                anchor: None,
                selected: None,
                lost: false,
                code: None,
                sequence: 0,
                last: None,
            })),
        }
    }
}

/// Owns the registry handle. Closing it also ends the watch, so every way of
/// losing this value releases the slot and the thread.
struct Opened {
    client: CollectionClient,
    handle: CollectionHandle,
}

impl Drop for Opened {
    fn drop(&mut self) {
        let _ = self.client.close(&self.handle);
    }
}

type Pages = BTreeMap<u64, Arc<Vec<CollectionItem>>>;

struct Model {
    client: CollectionClient,
    query: CollectionQuery,
    open: Option<Opened>,
    /// Registry revision the rows below came from. `None` without rows.
    revision: Option<u64>,
    /// What the mod sees instead. It also grows when a reopened query starts
    /// counting again, so an old click can never pass for a current one.
    version: u64,
    total: u64,
    pages: Pages,
    /// First and last wanted page.
    shown: (u64, u64),
    anchor: Option<CollectionAnchor>,
    selected: Option<u64>,
    lost: bool,
    code: Option<Error>,
    /// Identifies published rows, also between loads at one revision.
    sequence: u64,
    last: Option<Data>,
}

fn lock(model: &Mutex<Model>) -> MutexGuard<'_, Model> {
    model.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Model {
    fn fail(&mut self, code: Error) {
        self.clear();
        self.code = Some(code);
    }

    /// Forget the rows, but not which object was selected.
    fn clear(&mut self) {
        self.pages.clear();
        if self.revision.take().is_some() {
            self.sequence += 1;
        }
        self.total = 0;
        self.selected = None;
    }

    /// Show the newest contents. Everything is read from one view first, so a
    /// failure leaves the shown rows, revision and selection as they were.
    /// A change reported meanwhile needs no retry: if it altered the contents,
    /// the watch has an event for it, and otherwise these are the contents.
    fn load(&mut self, view: &CollectionView) -> Result<(), Error> {
        let state = view.state();
        let moved = self.revision != Some(state.revision);
        let last = state.total.saturating_sub(1) / PAGE;
        let first = self.shown.0.min(last);
        let mut pages = Pages::new();
        for page in first..=self.shown.1.clamp(first, last) {
            let kept = self.pages.get(&page).filter(|_| !moved).cloned();
            let items = match kept {
                Some(items) => items,
                None => Arc::new(view.page(page * PAGE, MAX_COLLECTION_PAGE)?.items),
            };
            pages.insert(page, items);
        }
        let found = match &self.anchor {
            Some(anchor) => Some(view.seek(anchor)?),
            None => None,
        };

        if moved {
            self.version += 1;
        }
        // Told of a revision already shown: the same rows, and no redraw.
        if moved || !pages.keys().eq(self.pages.keys()) {
            self.sequence += 1;
        }
        self.revision = Some(state.revision);
        self.total = state.total;
        self.pages = pages;
        self.code = None;
        match (found, &mut self.anchor) {
            (Some(Some(offset)), Some(anchor)) => {
                anchor.offset = offset;
                self.selected = Some(offset);
            },
            // Never the row that now stands at the old offset.
            (Some(None), _) => {
                (self.anchor, self.selected, self.lost) = (None, None, true);
            },
            _ => {},
        }
        Ok(())
    }

    fn refresh(&mut self) {
        let Some(open) = &self.open else {
            return;
        };
        let result = self
            .client
            .latest(&open.handle)
            .and_then(|view| self.load(&view));
        match result {
            // The handle has ended. Its watch is about to say why.
            Ok(()) | Err(Error::Stale) => {},
            Err(code) => self.fail(code),
        }
    }

    fn receive(&mut self, message: &Data) {
        let number = |data: Option<&Data>| {
            data.and_then(Data::as_i64)
                .and_then(|row| u64::try_from(row).ok()?.checked_sub(1))
        };
        let version = self.revision.map(|_| self.version.to_string());
        let current = |data: &Data| {
            version.is_some() && data.get("revision").and_then(Data::as_str) == version.as_deref()
        };
        if let Some(show) = message.get("show").filter(|show| current(show)) {
            let Some((first, last)) = number(show.get("first")).zip(number(show.get("last")))
            else {
                return;
            };
            // One row past each edge, so the next page loads before it shows.
            let first = first.saturating_sub(1) / PAGE;
            let last = (last.saturating_add(1) / PAGE)
                .clamp(first, first.saturating_add(MAX_LOADED_PAGES - 1));
            if self.shown != (first, last) {
                self.shown = (first, last);
                self.refresh();
            }
        } else if message.get("select").and_then(Data::as_bool) == Some(false) {
            (self.anchor, self.selected, self.lost) = (None, None, false);
        } else if let Some(row) = number(message.get("select")).filter(|_| current(message)) {
            let item = self
                .pages
                .get(&(row / PAGE))
                .and_then(|page| page.get((row % PAGE) as usize));
            if let Some(item) = item {
                self.anchor = Some(CollectionAnchor::new(
                    self.query.scope.clone(),
                    item.id.clone(),
                    row,
                ));
                (self.selected, self.lost) = (Some(row), false);
            }
        }
    }

    fn publish(&mut self, host: &Handle) {
        let ready = self.revision.is_some();
        let unchanged = self.last.as_ref().and_then(|last| {
            let Some(Data::VirtualList(rows)) = last.get("entries") else {
                return None;
            };
            (rows.revision() == self.sequence).then(|| rows.clone())
        });
        let entries = unchanged.unwrap_or_else(|| {
            SharedList::new(Arc::new(Rows {
                sequence: self.sequence,
                total: self.total as usize,
                pages: self.pages.clone(),
            }))
        });
        let optional = |value: Option<Data>| value.unwrap_or(Data::Nil);
        let data = Data::map([
            (
                "state",
                if ready {
                    "ready"
                } else {
                    "unavailable"
                }
                .into(),
            ),
            ("code", optional(self.code.map(|code| code.code().into()))),
            ("revision", self.version.to_string().into()),
            ("total", (entries.len() as i64).into()),
            ("entries", Data::VirtualList(entries)),
            (
                "selected",
                optional(self.selected.map(|row| (row as i64 + 1).into())),
            ),
            (
                "item",
                optional(
                    self.anchor
                        .as_ref()
                        .map(|anchor| anchor.item.to_string().into()),
                ),
            ),
            ("lost", self.lost.into()),
        ]);
        if self.last.as_ref() != Some(&data) {
            self.last = Some(data.clone());
            host.publish(data);
        }
    }
}

type Job = Box<dyn FnOnce() + Send>;

fn spawn(job: Job) -> std::io::Result<()> {
    thread::Builder::new()
        .name("collection-watch".into())
        .spawn(job)
        .map(drop)
}

/// Open the query and watch it from a thread of its own, which sleeps until
/// the owner reports a change.
fn open(shared: &Arc<Mutex<Model>>, host: &Handle, spawn: impl FnOnce(Job) -> std::io::Result<()>) {
    let mut model = lock(shared);
    // Release the old slot first, so reopening works at the handle limit.
    model.open = None;
    model.clear();
    if let Err(code) = start(&mut model, shared, host, spawn) {
        model.open = None;
        model.fail(code);
    }
    model.publish(host);
}

/// On any error the caller drops `model.open`, which closes the handle.
fn start(
    model: &mut Model,
    shared: &Arc<Mutex<Model>>,
    host: &Handle,
    spawn: impl FnOnce(Job) -> std::io::Result<()>,
) -> Result<(), Error> {
    let state = model.client.open(model.query.clone())?;
    let handle = state.handle;
    // From here on the handle has an owner, whatever fails next.
    model.open = Some(Opened {
        client: model.client.clone(),
        handle: handle.clone(),
    });
    let mut watch = model.client.watch(&handle, state.revision)?;
    let (shared, sink) = (Arc::downgrade(shared), host.clone());
    spawn(Box::new(move || {
        loop {
            let event = watch.recv().map(|_| ());
            if !changed(&shared, &handle, event, &sink) {
                break;
            }
        }
    }))
    .map_err(|_| Error::Unavailable)?;
    // The thread waits for this lock, so it cannot publish before this load.
    model.refresh();
    Ok(())
}

/// Returns whether to keep watching.
fn changed(
    shared: &Weak<Mutex<Model>>,
    handle: &CollectionHandle,
    event: Result<(), Error>,
    host: &Handle,
) -> bool {
    let Some(shared) = shared.upgrade() else {
        return false;
    };
    let mut model = lock(&shared);
    // Reopened meanwhile: that watch has its own thread.
    if model
        .open
        .as_ref()
        .is_none_or(|open| open.handle != *handle)
    {
        return false;
    }
    let mut watching = true;
    if let Err(code) = event {
        // An unreadable folder may recover. A closed handle does not.
        watching = model.client.current(handle) != Err(Error::Stale);
        if !watching {
            model.open = None;
        }
        model.fail(code);
    } else {
        model.refresh();
    }
    model.publish(host);
    watching
}

impl Native for CollectionProvider {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        open(&self.model, host, spawn);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if from != self.owner {
            return;
        }
        if message.get("reopen").and_then(Data::as_bool) == Some(true) {
            open(&self.model, host, spawn);
            return;
        }
        let mut model = lock(&self.model);
        model.receive(&message);
        model.publish(host);
    }
}

impl Drop for CollectionProvider {
    fn drop(&mut self) {
        // The watch thread may still hold the model for a moment.
        lock(&self.model).open = None;
    }
}

/// Only loaded pages. Reading a row never reaches the owner or takes a lock.
#[derive(Debug)]
struct Rows {
    sequence: u64,
    total: usize,
    pages: BTreeMap<u64, Arc<Vec<CollectionItem>>>,
}

impl ListSource for Rows {
    fn len(&self) -> usize {
        self.total
    }

    fn revision(&self) -> u64 {
        self.sequence
    }

    fn get(&self, index: usize) -> Option<Data> {
        let index = index as u64;
        let item = self
            .pages
            .get(&(index / PAGE))?
            .get((index % PAGE) as usize)?;
        Some(Data::map([
            ("id", item.id.to_string().into()),
            ("kind", item.kind.to_string().into()),
            ("label", item.label.clone().into()),
            (
                "size",
                item.size.map_or(Data::Nil, |size| (size as i64).into()),
            ),
            ("modified", item.modified.map_or(Data::Nil, Into::into)),
        ]))
    }
}

#[cfg(test)]
mod tests;
