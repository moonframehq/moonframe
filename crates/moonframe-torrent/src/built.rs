//! Immutable table snapshots. A tick replaces only changed rows. The UI
//! holds its own snapshot, so scrolling never locks the provider.
use {
    crate::{
        group,
        list::List,
        model::Torrent,
        policies::Index,
        summary::Tally,
        sync::Maindata,
        view::{self, Choice},
    },
    moonframe_core::{Data, ListSource, SharedList},
    serde_json::{Value, json},
    std::{
        collections::{BTreeSet, HashMap},
        sync::Arc,
    },
};

#[derive(Debug)]
struct Row {
    cells: Arc<Data>,
    checked: bool,
    risk: bool,
}

impl Row {
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cells, &other.cells)
            && self.checked == other.checked
            && self.risk == other.risk
    }
}

#[derive(Debug)]
struct Rows(Vec<Row>);

impl ListSource for Rows {
    fn len(&self) -> usize {
        self.0.len()
    }

    // Each changed snapshot gets a new identity, never mutated in place.
    fn revision(&self) -> u64 {
        0
    }

    fn get(&self, index: usize) -> Option<Data> {
        let row = self.0.get(index)?;
        let Data::Map(mut fields) = row.cells.as_ref().clone() else {
            return None;
        };
        fields.insert("checked".into(), row.checked.into());
        fields.insert("hit_and_run".into(), row.risk.into());
        Some(Data::Map(fields))
    }

    fn row_is_lazy(&self, _: usize) -> bool {
        true
    }

    fn field(&self, index: usize, key: &str) -> Option<Data> {
        let row = self.0.get(index)?;
        match key {
            "checked" => Some(row.checked.into()),
            "hit_and_run" => Some(row.risk.into()),
            _ => row.cells.get(key).cloned(),
        }
    }
}

#[derive(Default, Debug)]
struct Checked(Vec<String>);

impl ListSource for Checked {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn revision(&self) -> u64 {
        0
    }

    fn get(&self, index: usize) -> Option<Data> {
        self.0.get(index).cloned().map(Data::String)
    }
}

pub(crate) struct Table {
    pub rows: SharedList,
    pub checked: Data,
    pub selection: Value,
    /// How many torrents the rows list, headings aside.
    pub shown: usize,
    /// Several checked torrents together, or null.
    pub summary: Value,
}

/// The first sort and the second, each with its way.
type SortKey = (String, bool, Option<(String, bool)>);

#[derive(Default)]
pub(crate) struct Built {
    revision: Option<u64>,
    filters: Option<(u64, Value)>,
    // All three vectors follow Maindata's hash order.
    torrents: Vec<Torrent>,
    versions: Vec<u64>,
    cells: Vec<Arc<Data>>,
    order: Vec<usize>,
    sort: Option<SortKey>,
    /// Group headings as last built, by group key, so an unchanged one
    /// keeps its identity and the list its snapshot.
    headings: HashMap<String, Arc<Data>>,
    /// Each torrent's group under the grouping named, kept until it
    /// changes: a tick need not format 10,000 days again.
    group_keys: (String, Vec<Option<Arc<str>>>),
    previous: Option<(Arc<Rows>, SharedList)>,
    checked: Option<(Arc<Checked>, SharedList)>,
    batch: u64,
    risk: usize,
}

impl Built {
    pub(crate) fn update(&mut self, data: &Maindata) {
        if self.revision == Some(data.revision) {
            return;
        }
        self.revision = Some(data.revision);
        let same = self.torrents.len() == data.torrents.len()
            && self
                .torrents
                .iter()
                .zip(data.torrents.keys())
                .all(|(t, hash)| t.hash == *hash);
        if !same {
            // Realign on additions/removals without reformatting survivors.
            let mut old: HashMap<_, _> = self
                .torrents
                .drain(..)
                .zip(self.versions.drain(..))
                .zip(self.cells.drain(..))
                .map(|((t, v), cells)| (t.hash.clone(), (t, v, cells)))
                .collect();
            self.sort = None;
            self.filters = None;
            self.group_keys.1.clear();
            for hash in data.torrents.keys() {
                let (t, v, cells) = old
                    .remove(hash)
                    .unwrap_or_else(|| (Torrent::default(), u64::MAX, Arc::new(Data::Nil)));
                self.torrents.push(t);
                self.versions.push(v);
                self.cells.push(cells);
            }
        }
        // Versions and fields are keyed by the same hash in the same order.
        for (i, ((hash, fields), version)) in
            data.torrents.iter().zip(data.versions.values()).enumerate()
        {
            if self.versions[i] == version.fields {
                let current = &mut self.torrents[i];
                if current.seeding_time != version.seeded {
                    current.seeding_time = version.seeded;
                    if self.sort.as_ref().is_some_and(|(key, _, then)| {
                        key == "seeded" || then.as_ref().is_some_and(|(k, _)| k == "seeded")
                    }) {
                        self.sort = None;
                    }
                    let text = crate::format::duration(version.seeded);
                    if self.cells[i].get("seeded").and_then(Data::as_str) != Some(&text)
                        && let Data::Map(map) = Arc::make_mut(&mut self.cells[i])
                    {
                        map.insert("seeded".into(), text.into());
                    }
                }
                continue;
            }
            let t = Torrent::from_qbittorrent(hash, fields);
            let old = &self.torrents[i];
            if self.filters.is_some()
                && (old.category != t.category
                    || old.tags != t.tags
                    || old.private != t.private
                    || crate::model::STATUSES
                        .iter()
                        .any(|&(status, ..)| old.in_status(status) != t.in_status(status)))
            {
                self.filters = None;
            }
            if let Some((key, _, then)) = &self.sort
                && !view::same_order(&self.torrents[i], &t, &[
                    key.as_str(),
                    then.as_ref().map_or("", |(k, _)| k.as_str()),
                ])
            {
                self.sort = None;
            }
            let cells = view::row_after(&t, Some((&self.torrents[i], &self.cells[i])));
            if *self.cells[i] != cells {
                self.cells[i] = Arc::new(cells);
            }
            self.versions[i] = version.fields;
            if let Some(key) = self.group_keys.1.get_mut(i) {
                *key = None;
            }
            self.torrents[i] = t;
        }
    }

    pub(crate) fn filters(&mut self, data: &Maindata) -> Value {
        if let Some((version, value)) = &self.filters
            && *version == data.groups_revision
        {
            return value.clone();
        }
        let value = view::filters(data, &self.torrents);
        self.filters = Some((data.groups_revision, value.clone()));
        value
    }

    pub(crate) fn torrents(&self) -> &[Torrent] {
        &self.torrents
    }

    pub(crate) fn table(
        &mut self,
        data: &Maindata,
        choice: &Choice,
        list: &List,
        checks: &BTreeSet<String>,
        rules: &Index<'_>,
    ) -> Table {
        let then = list.then.clone().filter(|(key, _)| *key != choice.sort);
        let wanted = (choice.sort.clone(), choice.descending, then);
        if self.sort.as_ref() != Some(&wanted) {
            self.order = view::order(
                &self.torrents,
                (&wanted.0, wanted.1),
                wanted.2.as_ref().map(|(key, d)| (key.as_str(), *d)),
            );
            self.sort = Some(wanted);
        }
        let filter = view::Filter::new(data, choice);
        let mut tally = Tally::default();
        // Each listed row's torrent, to group them.
        let mut listed = Vec::new();
        let mut rows = Vec::with_capacity(self.order.len());
        let mut ids = Vec::with_capacity(checks.len());
        let mut risk = 0;
        let mut first = None;
        let mut selected = None;
        for &i in &self.order {
            let t = &self.torrents[i];
            let checked = checks.contains(&t.hash);
            let chosen = choice.selected.as_ref() == Some(&t.hash);
            if (matches!(choice.page.as_str(), "trackers" | "library") && !checked && !chosen)
                || !filter.shows(t)
            {
                continue;
            }
            let due = rules.risk(t);
            if checked {
                ids.push(t.hash.clone());
                risk += usize::from(due);
                first.get_or_insert(i);
                tally.add(t, due);
            }
            listed.push(i);
            if chosen {
                selected = Some((i, due));
            }
            rows.push(Row {
                cells: Arc::clone(&self.cells[i]),
                checked,
                risk: due,
            });
        }
        let shown = rows.len();
        let rows = if list.group.is_empty() {
            rows
        } else {
            self.grouped(rows, &listed, list)
        };
        let rows = if let Some((old, list)) = &self.previous
            && old.0.len() == rows.len()
            && old.0.iter().zip(&rows).all(|(a, b)| a.same(b))
        {
            list.clone()
        } else {
            let rows = Arc::new(Rows(rows));
            let list = SharedList::new(rows.clone());
            self.previous = Some((rows, list.clone()));
            list
        };
        // A compact, provider-owned selection keeps 10,000 hashes out of
        // every toolbar button and out of Luau's bounded message format.
        ids.sort_unstable();
        let count = ids.len();
        let checked = if let Some((old, list)) = &self.checked
            && old.0 == ids
            && risk == self.risk
        {
            list.clone()
        } else {
            self.batch = self.batch.wrapping_add(1);
            self.risk = risk;
            let ids = Arc::new(Checked(ids));
            let list = SharedList::new(ids.clone());
            self.checked = Some((ids, list.clone()));
            list
        };
        let selection = if count > 1 {
            json!({"hashes":{"batch":self.batch},"count":count,"risk":risk,"name":format!("{count} torrents")})
        } else if let Some((t, risk)) = first
            .map(|i| (&self.torrents[i], risk))
            .or_else(|| selected.map(|(i, due)| (&self.torrents[i], usize::from(due))))
        {
            json!({"hashes":[t.hash],"count":1,"risk":risk,"name":t.name})
        } else {
            Value::Null
        };
        Table {
            rows,
            checked: Data::VirtualList(checked),
            selection,
            shown,
            summary: tally.json(),
        }
    }

    /// The rows under a heading per group, in the groups' order, each
    /// group's rows in the sort's; a folded group's heading alone.
    fn grouped(&mut self, rows: Vec<Row>, listed: &[usize], list: &List) -> Vec<Row> {
        let by = list.group.as_str();
        if self.group_keys.0 != by || self.group_keys.1.len() != self.torrents.len() {
            self.group_keys = (by.to_owned(), vec![None; self.torrents.len()]);
        }
        let mut groups: HashMap<Arc<str>, Vec<(Row, usize)>> = HashMap::new();
        for (row, &i) in rows.into_iter().zip(listed) {
            let key = self.group_keys.1[i]
                .get_or_insert_with(|| group::key(&self.torrents[i], by).into());
            groups.entry(Arc::clone(key)).or_default().push((row, i));
        }
        let mut keys: Vec<Arc<str>> = groups.keys().cloned().collect();
        keys.sort_by(|a, b| group::before(by, a, b));
        let now = crate::now();
        let today = crate::format::day(now);
        let yesterday = crate::format::day(now - 86_400);
        let mut headings = HashMap::with_capacity(keys.len());
        let mut out = Vec::new();
        for key in keys {
            let members = groups.remove(&key).unwrap_or_default();
            let collapsed = list.collapsed(&key);
            let size = members.iter().map(|(_, i)| self.torrents[*i].size).sum();
            let cells = group::heading(
                &key,
                group::title(by, &key, &today, &yesterday),
                members.len(),
                size,
                collapsed,
            );
            let cells = match self.headings.remove(&*key) {
                Some(old) if *old == cells => old,
                _ => Arc::new(cells),
            };
            headings.insert(key.to_string(), Arc::clone(&cells));
            out.push(Row {
                cells,
                checked: members.iter().all(|(row, _)| row.checked),
                risk: false,
            });
            if !collapsed {
                out.extend(members.into_iter().map(|(row, _)| row));
            }
        }
        self.headings = headings;
        out
    }

    pub(crate) fn batch(&self, token: u64) -> Option<&[String]> {
        let (checked, _) = self.checked.as_ref()?;
        (token == self.batch && checked.0.len() > 1).then_some(&checked.0)
    }
}
