//! The torrents and their table rows as last built, built again only for
//! the torrents sync says changed. Every tick publishes the whole list;
//! building and formatting every row of a large library each second was
//! most of a tick (see bench.rs).

use {
    crate::{model::Torrent, sync::Maindata, view},
    serde_json::Value,
    std::collections::HashMap,
};

#[derive(Default)]
pub(crate) struct Built {
    /// In the order of `Maindata::torrents`, with the version each was
    /// built from.
    hashes: Vec<String>,
    versions: Vec<u64>,
    torrents: Vec<Torrent>,
    /// Each torrent's row, and the version it was built from.
    rows: HashMap<String, (u64, Value)>,
}

impl Built {
    /// Catch up with `data`: build again what changed since.
    pub(crate) fn update(&mut self, data: &Maindata) {
        let same = self.hashes.len() == data.torrents.len()
            && self
                .hashes
                .iter()
                .zip(data.torrents.keys())
                .all(|(a, b)| a == b);
        if !same {
            // Torrents came or went: line up again, keeping the rows that
            // are still current.
            self.hashes = data.torrents.keys().cloned().collect();
            self.versions = vec![u64::MAX; self.hashes.len()];
            self.torrents = vec![Torrent::default(); self.hashes.len()];
            self.rows.retain(|hash, _| data.torrents.contains_key(hash));
        }
        for (index, (hash, fields)) in data.torrents.iter().enumerate() {
            let version = data.versions.get(hash).copied().unwrap_or(0);
            if self.versions[index] == version {
                continue;
            }
            let torrent = Torrent::from_qbittorrent(hash, fields);
            if self
                .rows
                .get(hash)
                .is_none_or(|(built, _)| *built != version)
            {
                self.rows
                    .insert(hash.clone(), (version, view::row(&torrent)));
            }
            self.torrents[index] = torrent;
            self.versions[index] = version;
        }
    }

    /// Every torrent, in hash order.
    pub(crate) fn torrents(&self) -> &[Torrent] {
        &self.torrents
    }

    /// `torrent`'s row.
    pub(crate) fn row(&self, torrent: &Torrent) -> Value {
        self.rows
            .get(&torrent.hash)
            .map_or_else(|| view::row(torrent), |(_, row)| row.clone())
    }
}
