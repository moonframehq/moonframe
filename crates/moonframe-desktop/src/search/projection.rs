//! Shared ranking for explicit host projections and worker results.
use {
    crate::{Error, MAX_QUERY_BYTES, valid_label},
    std::collections::BTreeSet,
};

pub const MAX_SEARCH_ENTRIES: usize = 1024;
pub const MAX_SEARCH_RESULTS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SearchKind {
    // keep-sorted start
    Application,
    Collection,
    Command,
    Object,
    // keep-sorted end
}

/// Display metadata. A key identifies a row, never permission to act.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchEntry<K> {
    pub id: K,
    pub kind: SearchKind,
    pub label: String,
    pub source: String,
}

/// Rank only the host's currently visible rows. Rebuild this slice on change
/// and verify the exact key (including its generation) again before use.
/// Equal scores preserve host order, including for an empty query.
pub fn search_projection<'a, K: Ord>(
    entries: &'a [SearchEntry<K>],
    text: &str,
    limit: usize,
) -> Result<Vec<&'a SearchEntry<K>>, Error> {
    let query = Query::new(text, limit)?;
    if entries.len() > MAX_SEARCH_ENTRIES {
        return Err(Error::TooLarge);
    }
    let mut seen = BTreeSet::new();
    let mut ranked = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        if !valid_label(&entry.label) || !valid_label(&entry.source) {
            return Err(Error::Invalid);
        }
        if !seen.insert(&entry.id) {
            return Err(Error::Conflict);
        }
        if let Some(score) = query.score(entry) {
            ranked.push((score, index));
        }
    }
    Ok(query
        .top(&mut ranked)
        .iter()
        .map(|&(_, i)| &entries[i])
        .collect())
}

pub(super) struct Query {
    text: String,
    limit: usize,
}

impl Query {
    pub(super) fn new(text: &str, limit: usize) -> Result<Self, Error> {
        if !(1..=MAX_SEARCH_RESULTS).contains(&limit)
            || text.len() > MAX_QUERY_BYTES
            || text.chars().any(char::is_control)
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            text: text.trim().to_lowercase(),
            limit,
        })
    }

    pub(super) fn score<K>(&self, entry: &SearchEntry<K>) -> Option<u8> {
        if self.text.is_empty() {
            return Some(0);
        }
        self.rank(&entry.label)
            .or_else(|| self.rank(&entry.source).map(|rank| rank + 4))
    }

    fn rank(&self, field: &str) -> Option<u8> {
        let field = field.trim().to_lowercase();
        if field == self.text {
            return Some(0);
        }
        if field.starts_with(&self.text) {
            return Some(1);
        }
        let first = field.find(&self.text)?;
        // A later word boundary can overlap the first match (xfoo-foo-foo).
        // Check starts following separators, including multibyte ones.
        let boundary = field.char_indices().any(|(i, c)| {
            let start = i + c.len_utf8();
            start >= first && !c.is_alphanumeric() && field[start..].starts_with(&self.text)
        });
        Some(if boundary {
            2
        } else {
            3
        })
    }

    pub(super) fn top<'a>(&self, ranked: &'a mut [(u8, usize)]) -> &'a [(u8, usize)] {
        let best = if ranked.len() > self.limit {
            ranked.select_nth_unstable(self.limit).0
        } else {
            ranked
        };
        best.sort_unstable();
        best
    }
}
