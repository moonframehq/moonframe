//! A board and the rules of changing it.
//!
//! Each value of an item knows the revision that last wrote it. A change says
//! which revision its writer looked at, and is refused, whole, if a value it
//! would write over was written since by someone else: two who set different
//! fields of one item both succeed.
//!
//! Undo is per writer. It brings back what their last change replaced,
//! except where someone wrote over it since.

// keep-sorted start
mod change;
mod item;
mod log;
mod order;
// keep-sorted end

use {
    crate::threads::{Noted, Threads},
    item::{KIND, ORDER, Slot, THERE},
    log::{Log, Part, Was},
    serde_json::{Value, json},
    std::collections::{BTreeMap, BTreeSet},
};
pub use {
    change::{Change, MOST_OPS, Op, Refused},
    item::Fields,
};
pub(crate) use {
    item::{Item, is_id},
    log::{Entry, State},
};

/// Items a board may have.
pub const MOST_ITEMS: usize = 5_000;
/// Bytes they may take, as JSON. Removed ones kept for undo are over these.
pub const MOST_BYTES: usize = 8 * 1024 * 1024;
/// Removed items kept for undo: as many as one change can remove.
const MOST_GONE: usize = MOST_ITEMS;

/// A board as it is, and how it came to be so.
#[derive(Clone, Debug, Default)]
pub struct Board {
    pub(crate) id: String,
    pub(crate) title: String,
    /// What its items are, whose rules a change must keep.
    pub(crate) kind: String,
    pub(crate) revision: u64,
    /// Removed items up to this revision may be forgotten: who saw less has
    /// to read all of it.
    pub(crate) floor: u64,
    items: BTreeMap<String, Item>,
    sizes: BTreeMap<String, usize>,
    bytes: usize,
    count: usize,
    log: Log,
    pub(crate) threads: Threads,
}

/// What a change made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    pub revision: u64,
    /// Not where the board was so already: the revision is then an older
    /// change's.
    pub new: bool,
}

/// A change under way: the items are changed, and what they were is here.
/// [`Board::keep`] makes it last, [`Board::back`] takes it back.
#[derive(Debug, Default)]
pub(crate) struct Draft {
    pub(crate) revision: u64,
    pub(crate) entry: Option<Entry>,
    /// Changes whose state is another now.
    pub(crate) states: Vec<(u64, State)>,
    /// The items it touched, as they are kept; none once forgotten.
    pub(crate) bodies: BTreeMap<String, String>,
    were: BTreeMap<String, Option<Item>>,
    /// What it touched is counted.
    settled: bool,
    parts: BTreeMap<(String, String), Part>,
}

impl Draft {
    pub(crate) fn made(&self) -> Made {
        Made {
            revision: self.revision,
            new: !self.were.is_empty(),
        }
    }
}

/// What a change came to: a draft to keep, or what the same one made when it
/// was sent before.
#[derive(Debug)]
pub(crate) enum Drafted {
    // keep-sorted start
    Again(Made),
    New(Draft),
    // keep-sorted end
}

impl Board {
    pub fn new(id: &str, title: &str, kind: &str) -> Self {
        Self {
            id: id.to_owned(),
            title: title.to_owned(),
            kind: kind.to_owned(),
            ..Self::default()
        }
    }

    /// One read back from where it was kept.
    pub(crate) fn kept(
        head: Self,
        items: impl IntoIterator<Item = (String, usize, Item)>,
        entries: impl IntoIterator<Item = Entry>,
    ) -> Self {
        let mut board = head;
        for (id, size, item) in items {
            board.bytes += size;
            board.count += usize::from(item.there());
            board.sizes.insert(id.clone(), size);
            board.items.insert(id, item);
        }
        for entry in entries {
            board.log.push(entry);
        }
        board
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The bytes it takes, about.
    pub(crate) fn size(&self) -> usize {
        self.bytes + self.log.size() + self.threads.size()
    }

    /// Items that are there.
    pub fn count(&self) -> usize {
        self.count
    }

    // Reading ----------------------------------------------------------------

    pub(crate) fn there(&self, id: &str) -> Option<&Item> {
        self.items.get(id).filter(|item| item.there())
    }

    pub(crate) fn all_there(&self) -> impl Iterator<Item = (&str, &Item)> {
        self.items
            .iter()
            .filter(|(_, item)| item.there())
            .map(|(id, item)| (id.as_str(), item))
    }

    /// The board as it is, or what changed after `since`: items as they are
    /// now, and those removed. All of it when `since` is too long ago, or of
    /// a board this never was: `since` is then not in the answer.
    pub fn read(&self, since: Option<u64>) -> Value {
        let since = since.filter(|since| (self.floor..=self.revision).contains(since));
        let after = since.unwrap_or_default();
        let mut items: Vec<(&str, &str, &Item)> = Vec::new();
        let mut removed: Vec<&str> = Vec::new();
        for (id, item) in &self.items {
            if item.there() {
                if since.is_none() || item.revision > after {
                    items.push((item.order(), id, item));
                }
            } else if since.is_some() && item.revision > after {
                removed.push(id);
            }
        }
        items.sort_by_key(|(order, id, _)| (*order, *id));
        let items: Vec<Value> = items.iter().map(|(_, id, item)| item.shown(id)).collect();
        let mut told = json!({
            "id": self.id, "title": self.title, "kind": self.kind, "revision": self.revision,
            "items": items, "removed": removed,
        });
        if let Some(since) = since {
            told["since"] = since.into();
        }
        let (threads, all) = self.threads.read(after);
        told["threads"] = threads.into();
        told["all_threads"] = all.into();
        told
    }

    /// Up to `most` items someone other than `by` changed after `seen`.
    pub(crate) fn news(&self, by: &str, seen: u64, most: usize) -> Vec<Value> {
        self.items
            .iter()
            .filter(|(_, item)| item.revision > seen && item.others(by) > seen)
            .take(most)
            .map(|(id, item)| {
                if item.there() {
                    item.shown(id)
                } else {
                    json!({ "id": id, "removed": true, "by": item.by() })
                }
            })
            .collect()
    }

    /// Makes what someone said last, which is a revision too: whoever follows
    /// the board hears of it.
    pub(crate) fn note(&mut self, noted: Noted) {
        self.revision += 1;
        self.threads.keep(noted);
    }

    // Changing ---------------------------------------------------------------

    /// Makes `change`, for good.
    pub fn apply(&mut self, change: &Change) -> Result<Made, Refused> {
        match self.draft(change)? {
            Drafted::Again(made) => Ok(made),
            Drafted::New(draft) => {
                let made = draft.made();
                self.keep(draft);
                Ok(made)
            },
        }
    }

    /// Makes `change` as far as [`Self::back`] can still take it back.
    pub(crate) fn draft(&mut self, change: &Change) -> Result<Drafted, Refused> {
        if let Some(entry) = self.log.find(&change.by, &change.id) {
            return Ok(Drafted::Again(entry.made()));
        }
        if change.ops.is_empty() || change.ops.len() > MOST_OPS {
            return Err(format!("a change takes 1 to {MOST_OPS} operations").into());
        }
        self.under_way(&change.by, &change.id, |board, draft| {
            let mut named = BTreeSet::new();
            for op in &change.ops {
                board.op(draft, change, op)?;
                if let Op::Put { id, .. } | Op::Set { id, .. } = op {
                    named.insert(id.as_str());
                }
            }
            draft.states = board
                .log
                .undone(&change.by)
                .into_iter()
                .map(|n| (n, State::Over))
                .collect();
            board.rules(draft, &change.by, &named, Some(change))?;
            Ok(State::Done)
        })
    }

    /// Takes back `by`'s last change, or with `again` makes the last one
    /// taken back once more.
    pub(crate) fn undo(&mut self, by: &str, id: &str, again: bool) -> Result<Drafted, Refused> {
        if let Some(entry) = self.log.find(by, id) {
            return Ok(Drafted::Again(entry.made()));
        }
        // Those there is nothing left of are passed over.
        let mut over = Vec::new();
        let found = self.log.turnable(by, again).find_map(|entry| {
            let writes = self.turned(by, entry, again);
            if writes.is_empty() {
                over.push((entry.n, State::Over));
            }
            (!writes.is_empty()).then_some((entry.n, writes))
        });
        let Some((n, writes)) = found else {
            let what = if again {
                "do again"
            } else {
                "undo"
            };
            return Err(format!("there is nothing of yours to {what}").into());
        };
        self.under_way(by, id, |board, draft| {
            for (item, slot, to) in writes {
                board.write(draft, by, &item, &slot, to);
            }
            draft.states = over;
            draft.states.push((
                n,
                if again {
                    State::Done
                } else {
                    State::Undone
                },
            ));
            board.rules(draft, by, &BTreeSet::new(), None)?;
            Ok(State::Over)
        })
    }

    /// Does `work` on a draft; what it changed is taken back if it fails.
    fn under_way(
        &mut self,
        by: &str,
        id: &str,
        work: impl FnOnce(&mut Self, &mut Draft) -> Result<State, Refused>,
    ) -> Result<Drafted, Refused> {
        let mut draft = Draft {
            revision: self.revision + 1,
            ..Draft::default()
        };
        let done = work(self, &mut draft).and_then(|state| {
            self.settle(&mut draft);
            self.fits()?;
            Ok(state)
        });
        match done {
            Ok(state) => {
                let parts = std::mem::take(&mut draft.parts);
                let parts: Vec<Part> = parts.into_values().collect();
                if parts.is_empty() {
                    draft.revision = self.revision;
                }
                draft.entry = Some(Entry {
                    n: self.log.next(),
                    id: id.to_owned(),
                    by: by.to_owned(),
                    revision: draft.revision,
                    // One that changed nothing has nothing to undo.
                    state: if parts.is_empty() {
                        State::Over
                    } else {
                        state
                    },
                    parts,
                });
                Ok(Drafted::New(draft))
            },
            Err(refused) => {
                self.back(draft);
                Err(refused)
            },
        }
    }

    /// Makes a draft last: the entries and the removed items it leaves no
    /// room for go, which it returns.
    pub(crate) fn keep(&mut self, draft: Draft) -> (Option<u64>, Vec<String>) {
        self.revision = draft.revision;
        for (n, state) in draft.states {
            self.log.mark(n, state);
        }
        if let Some(entry) = draft.entry {
            self.log.push(entry);
        }
        (self.log.trim(), self.forget())
    }

    /// Takes a draft back.
    pub(crate) fn back(&mut self, draft: Draft) {
        for (id, was) in draft.were {
            let now = self.items.remove(&id);
            if draft.settled {
                self.count += usize::from(was.as_ref().is_some_and(Item::there));
                self.count -= usize::from(now.is_some_and(|item| item.there()));
                let size = was
                    .as_ref()
                    .and_then(|item| serde_json::to_string(item).ok())
                    .map_or(0, |body| body.len());
                self.resize(&id, size);
            }
            if let Some(was) = was {
                self.items.insert(id, was);
            }
        }
    }

    fn resize(&mut self, id: &str, size: usize) {
        let was = if size == 0 {
            self.sizes.remove(id)
        } else {
            self.sizes.insert(id.to_owned(), size)
        };
        self.bytes = self.bytes + size - was.unwrap_or_default();
    }

    /// Counts what the draft touched anew.
    fn settle(&mut self, draft: &mut Draft) {
        draft.settled = true;
        for (id, was) in &draft.were {
            let Some(item) = self.items.get(id) else {
                continue;
            };
            let there = item.there();
            let body = serde_json::to_string(item).unwrap_or_default();
            self.resize(id, body.len());
            draft.bodies.insert(id.clone(), body);
            self.count += usize::from(there);
            self.count -= usize::from(was.as_ref().is_some_and(Item::there));
        }
    }

    fn fits(&self) -> Result<(), Refused> {
        if self.count > MOST_ITEMS {
            return Err(format!("a board has {MOST_ITEMS} items at most").into());
        }
        // Only a board with this much, removed items too, may have too much.
        if self.bytes <= MOST_BYTES {
            return Ok(());
        }
        let size = |(id, _)| self.sizes.get(id).copied().unwrap_or_default();
        if self.all_there().map(size).sum::<usize>() > MOST_BYTES {
            return Err("the board is full: remove something first"
                .to_owned()
                .into());
        }
        Ok(())
    }

    /// Forgets the removed items there is no room for, the oldest first. All
    /// a change removed goes at once, as undo brings it back whole or not at
    /// all, and what the last one removed stays.
    fn forget(&mut self) -> Vec<String> {
        // A board nearly full needs the room for what is there.
        let full = |board: &Self| board.bytes > MOST_BYTES / 4 * 3;
        let mut left = self.items.len() - self.count;
        if left == 0 || (left <= MOST_GONE && !full(self)) {
            return Vec::new();
        }
        let mut gone: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        for (id, item) in &self.items {
            if !item.there() && item.revision < self.revision {
                gone.entry(item.revision).or_default().push(id.clone());
            }
        }
        let mut forgotten = Vec::new();
        for (revision, ids) in gone {
            // Some more than needed, so that it is not looked for at each change.
            if left <= MOST_GONE / 10 * 9 && !full(self) {
                break;
            }
            self.floor = self.floor.max(revision);
            left -= ids.len();
            for id in ids {
                self.items.remove(&id);
                self.resize(&id, 0);
                forgotten.push(id);
            }
        }
        forgotten
    }

    // One operation ----------------------------------------------------------

    /// Writes a value, unless it is that already.
    fn write(&mut self, draft: &mut Draft, by: &str, id: &str, slot: &str, now: Was) {
        let item = self.items.get(id);
        let old = item.and_then(|item| item.slots.get(slot));
        if old.map_or(now.value.is_null(), |old| old.value == now.value) {
            return;
        }
        draft
            .were
            .entry(id.to_owned())
            .or_insert_with(|| item.cloned());
        let was = old.map(Was::from).unwrap_or_default();
        draft
            .parts
            .entry((id.to_owned(), slot.to_owned()))
            .and_modify(|part| part.now = now.clone())
            .or_insert_with(|| Part {
                item: id.to_owned(),
                slot: slot.to_owned(),
                was,
                now: now.clone(),
            });
        let item = self.items.entry(id.to_owned()).or_default();
        item.revision = draft.revision;
        item.slots.insert(slot.to_owned(), Slot {
            value: now.value,
            revision: draft.revision,
            by: by.to_owned(),
            mark: now.mark,
        });
    }

    fn set(&mut self, draft: &mut Draft, by: &str, id: &str, slot: &str, value: Value) {
        let mark = draft.revision;
        self.write(draft, by, id, slot, Was { value, mark });
    }

    /// Refuses a change to `slots` of an item someone else wrote since the
    /// change's writer looked; to any of it without `slots`.
    fn unseen(&self, change: &Change, id: &str, slots: Option<&[&str]>) -> Result<(), Refused> {
        let Some(item) = self.items.get(id) else {
            return Ok(());
        };
        let clash = item.slots.iter().find(|(name, slot)| {
            slot.revision > change.seen
                && slot.by != change.by
                && slots.is_none_or(|slots| slots.contains(&name.as_str()))
        });
        let Some((name, slot)) = clash else {
            return Ok(());
        };
        let what = match name.as_str() {
            THERE if !item.there() => format!("`{id}` was removed"),
            name if name.starts_with('#') => format!("`{id}` was changed"),
            name => format!("`{name}` of `{id}` was changed"),
        };
        Err(Refused {
            why: format!(
                "{what} at revision {}, after the {} you saw. Nothing was done",
                slot.revision, change.seen
            ),
            now: item.there().then(|| item.shown(id)).into_iter().collect(),
        })
    }

    fn op(&mut self, draft: &mut Draft, change: &Change, op: &Op) -> Result<(), Refused> {
        let by = change.by.as_str();
        match op {
            Op::Put {
                id,
                kind,
                fields,
                after,
            } => {
                if !is_id(id) {
                    return Err(
                        format!("`{id}` is no id: up to 64 letters, digits, - and _").into(),
                    );
                }
                named(fields)?;
                self.unseen(change, id, None)?;
                let old: Vec<String> = self
                    .items
                    .get(id)
                    .map(|item| item.fields().map(|(name, _)| name.to_owned()).collect())
                    .unwrap_or_default();
                let fresh = self.there(id).is_none();
                if fresh || after.is_some() {
                    let order = self.place(id, after.as_deref(), true)?;
                    self.set(draft, by, id, ORDER, order.into());
                }
                self.set(draft, by, id, THERE, true.into());
                self.set(draft, by, id, KIND, kind.clone().into());
                for name in old.iter().filter(|name| !fields.contains_key(*name)) {
                    self.set(draft, by, id, name, Value::Null);
                }
                for (name, value) in fields {
                    self.set(draft, by, id, name, value.clone());
                }
            },
            Op::Set { id, fields } => {
                named(fields)?;
                self.must_be_there(change, id)?;
                let names: Vec<&str> = fields.keys().map(String::as_str).collect();
                self.unseen(change, id, Some(&names))?;
                for (name, value) in fields {
                    self.set(draft, by, id, name, value.clone());
                }
            },
            Op::Move { id, after } => {
                self.must_be_there(change, id)?;
                self.unseen(change, id, Some(&[ORDER]))?;
                let order = self.place(id, after.as_deref(), false)?;
                self.set(draft, by, id, ORDER, order.into());
            },
            Op::Remove { id } => {
                if self.there(id).is_some() {
                    self.unseen(change, id, None)?;
                    self.set(draft, by, id, THERE, false.into());
                }
            },
        }
        Ok(())
    }

    fn must_be_there(&self, change: &Change, id: &str) -> Result<(), Refused> {
        if self.there(id).is_some() {
            return Ok(());
        }
        self.unseen(change, id, Some(&[THERE]))?;
        Err(format!("there is no `{id}` on the board").into())
    }

    /// The order that puts `id` right after `after`; without one, last if
    /// `last`, else first.
    fn place(&self, id: &str, after: Option<&str>, last: bool) -> Result<String, Refused> {
        let orders = || {
            self.all_there()
                .filter(|(other, _)| *other != id)
                .map(|(_, item)| item.order())
        };
        let Some(after) = after else {
            return Ok(if last {
                order::last(orders().max())
            } else {
                order::first(orders().min())
            });
        };
        let Some(before) = self.there(after).filter(|_| after != id) else {
            return Err(format!("there is no `{after}` to put `{id}` after").into());
        };
        let low = before.order();
        Ok(match orders().filter(|order| *order > low).min() {
            Some(high) => order::between(low, high),
            None => order::last(Some(low)),
        })
    }

    /// What taking `entry` back would write, or with `again` making it once
    /// more: nothing where someone wrote since.
    fn turned(&self, by: &str, entry: &Entry, again: bool) -> Vec<(String, String, Was)> {
        let ways = |part: &Part| {
            if again {
                (part.was.clone(), part.now.clone())
            } else {
                (part.now.clone(), part.was.clone())
            }
        };
        let goes = |part: &Part| part.slot == THERE && ways(part).1.value != Value::Bool(true);
        // One others worked on stays, though who made it takes that back; so
        // does one their work stands on, such as its page.
        let mut stays: BTreeSet<&str> = BTreeSet::new();
        if self.kind == crate::diagram::KIND
            && entry.parts.iter().any(|part| goes(part) || carries(part))
        {
            for (_, item) in self.all_there() {
                if item.others(by) > entry.revision {
                    stays.extend(crate::diagram::stands_on(item));
                }
            }
        }
        stays.extend(
            entry
                .parts
                .iter()
                .filter(|part| goes(part))
                .map(|part| part.item.as_str())
                .filter(|id| {
                    self.items
                        .get(*id)
                        .is_some_and(|item| item.others(by) > entry.revision)
                }),
        );
        let stays: BTreeSet<&str> = entry
            .parts
            .iter()
            .filter(|part| goes(part) || carries(part))
            .map(|part| part.item.as_str())
            .filter(|id| stays.contains(id))
            .collect();
        entry
            .parts
            .iter()
            .filter(|part| !stays.contains(part.item.as_str()))
            .filter_map(|part| {
                let (from, to) = ways(part);
                let item = self.items.get(&part.item);
                let mark = item
                    .and_then(|item| item.slots.get(&part.slot))
                    .map_or(0, |slot| slot.mark);
                (mark == from.mark).then(|| (part.item.clone(), part.slot.clone(), to))
            })
            .collect()
    }

    /// What the board's kind asks: `named` are the items the change gave,
    /// which must be right; the others follow, unless someone else worked on
    /// them since the writer of `change` looked.
    fn rules(
        &mut self,
        draft: &mut Draft,
        by: &str,
        named: &BTreeSet<&str>,
        change: Option<&Change>,
    ) -> Result<(), Refused> {
        if self.kind != crate::diagram::KIND {
            return Ok(());
        }
        // An undo may bring back what stood on something gone since.
        let removes = draft.were.keys().any(|id| self.there(id).is_none());
        let moves = draft
            .parts
            .values()
            .any(|part| carries(part) && draft.were.get(&part.item).is_some_and(Option::is_some));
        if removes || moves || named.is_empty() {
            for lost in crate::diagram::lost(self, named) {
                if let Some(change) = change {
                    self.unseen(change, &lost, None)?;
                }
                self.set(draft, by, &lost, THERE, false.into());
            }
            for stray in crate::diagram::strays(self, named) {
                if let Some(change) = change {
                    self.unseen(change, &stray, Some(&["layer"]))?;
                }
                self.set(draft, by, &stray, "layer", Value::Null);
            }
        }
        for id in draft.were.keys() {
            if let Some(item) = self.there(id) {
                crate::diagram::check(self, id, item)?;
            }
        }
        crate::diagram::draws(self)?;
        Ok(())
    }
}

/// Whether what stands on the item may not any more, once this is another.
fn carries(part: &Part) -> bool {
    matches!(part.slot.as_str(), KIND | "page")
}

fn named(fields: &Fields) -> Result<(), Refused> {
    for name in fields.keys() {
        if !is_id(name) {
            return Err(format!("`{name}` is no field: up to 64 letters, digits, - and _").into());
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
