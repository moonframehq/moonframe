//! Immutable table snapshots. A tick replaces only changed rows. The UI
//! holds its own snapshot, so scrolling never locks the provider.
use {
    crate::{
        model::Torrent,
        policies::Index,
        sync::Maindata,
        view::{self, Choice},
    },
    moonframe_core::{Data, ListSource, SharedList},
    serde_json::{Value, json},
    std::{collections::BTreeSet, sync::Arc},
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
}

#[derive(Default)]
pub(crate) struct Built {
    revision: Option<u64>,
    filters: Option<(u64, Value)>,
    // All three vectors follow Maindata's hash order.
    torrents: Vec<Torrent>,
    versions: Vec<u64>,
    cells: Vec<Arc<Data>>,
    order: Vec<usize>,
    sort: Option<(String, bool)>,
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
            let mut old: std::collections::HashMap<_, _> = self
                .torrents
                .drain(..)
                .zip(self.versions.drain(..))
                .zip(self.cells.drain(..))
                .map(|((t, v), cells)| (t.hash.clone(), (t, v, cells)))
                .collect();
            self.sort = None;
            self.filters = None;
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
                        .any(|(id, ..)| old.in_status(id) != t.in_status(id)))
            {
                self.filters = None;
            }
            if let Some((key, _)) = &self.sort
                && !view::same_order(&self.torrents[i], &t, key)
            {
                self.sort = None;
            }
            let cells = view::row(&t);
            if *self.cells[i] != cells {
                self.cells[i] = Arc::new(cells);
            }
            self.versions[i] = version.fields;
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
        checks: &BTreeSet<String>,
        rules: &Index<'_>,
    ) -> Table {
        if !self
            .sort
            .as_ref()
            .is_some_and(|(key, desc)| *key == choice.sort && *desc == choice.descending)
        {
            self.order = view::order(&self.torrents, &choice.sort, choice.descending);
            self.sort = Some((choice.sort.clone(), choice.descending));
        }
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
                || !view::shown(data, choice, t)
            {
                continue;
            }
            let due = rules.risk(t);
            if checked {
                ids.push(t.hash.clone());
                risk += usize::from(due);
                first.get_or_insert(t);
            }
            if chosen {
                selected = Some((t, due));
            }
            rows.push(Row {
                cells: Arc::clone(&self.cells[i]),
                checked,
                risk: due,
            });
        }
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
            .map(|t| (t, risk))
            .or_else(|| selected.map(|(t, due)| (t, usize::from(due))))
        {
            json!({"hashes":[t.hash],"count":1,"risk":risk,"name":t.name})
        } else {
            Value::Null
        };
        Table {
            rows,
            checked: Data::VirtualList(checked),
            selection,
        }
    }

    pub(crate) fn batch(&self, token: u64) -> Option<&[String]> {
        let (checked, _) = self.checked.as_ref()?;
        (token == self.batch && checked.0.len() > 1).then_some(&checked.0)
    }
}
