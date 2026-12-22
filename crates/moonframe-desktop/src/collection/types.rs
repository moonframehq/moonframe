//! Serializable values. None of them conveys authority.
use {
    crate::{Error, HostId, Kind, ProviderId, identifiers},
    serde::{Deserialize, Serialize},
};

identifiers!(CollectionHandle, CollectionId, ItemId);

/// Most items in one [`CollectionPage`].
pub const MAX_COLLECTION_PAGE: usize = 256;
/// Most handles one client may keep open.
pub const MAX_COLLECTION_HANDLES: usize = 64;
/// Longest query text, in bytes.
pub const MAX_QUERY_BYTES: usize = 256;
pub const COLLECTION_ANCHOR_VERSION: u16 = 1;

/// Names one collection of one owner. Naming it does not authorize it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionScope {
    pub origin: HostId,
    pub provider: ProviderId,
    pub collection: CollectionId,
}

/// What a grant allows beyond listing visible items. Both are off by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CollectionAccess {
    pub search: bool,
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionSort {
    // keep-sorted start
    Kind,
    Modified,
    #[default]
    Name,
    Size,
    // keep-sorted end
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionQuery {
    pub scope: CollectionScope,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub sort: CollectionSort,
    #[serde(default)]
    pub descending: bool,
    #[serde(default)]
    pub hidden: bool,
}

impl CollectionQuery {
    /// Every visible item, by name.
    pub fn all(scope: CollectionScope) -> Self {
        Self {
            scope,
            text: String::new(),
            sort: CollectionSort::default(),
            descending: false,
            hidden: false,
        }
    }

    pub(super) fn validate(&self) -> Result<(), Error> {
        if self.text.len() > MAX_QUERY_BYTES || self.text.chars().any(char::is_control) {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}

/// Display metadata of one object. A path never appears here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionItem {
    pub id: ItemId,
    pub kind: Kind,
    pub label: String,
    /// Bytes, where that means something.
    pub size: Option<u64>,
    /// Unix seconds.
    pub modified: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionState {
    pub handle: CollectionHandle,
    #[serde(with = "crate::decimal")]
    pub revision: u64,
    #[serde(with = "crate::decimal")]
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionPage {
    #[serde(with = "crate::decimal")]
    pub revision: u64,
    #[serde(with = "crate::decimal")]
    pub start: u64,
    pub items: Vec<CollectionItem>,
    /// Start of the following page at this same revision.
    #[serde(with = "optional_decimal")]
    pub next: Option<u64>,
    #[serde(with = "crate::decimal")]
    pub total: u64,
}

/// New contents. It carries no rows: page again, and seek the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionEvent {
    #[serde(with = "crate::decimal")]
    pub revision: u64,
    #[serde(with = "crate::decimal")]
    pub total: u64,
    /// Changes in between were skipped or lost. Drop anything derived by
    /// counting events.
    pub gap: bool,
}

/// Enough to find an object again after a reorder, a reopen or a restart. It
/// is safe to persist and grants nothing: the host authorizes the scope anew.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionAnchor {
    pub version: u16,
    pub scope: CollectionScope,
    pub item: ItemId,
    /// Last known position. Use it to place a scroll, never a selection.
    #[serde(with = "crate::decimal")]
    pub offset: u64,
}

impl CollectionAnchor {
    pub fn new(scope: CollectionScope, item: ItemId, offset: u64) -> Self {
        Self {
            version: COLLECTION_ANCHOR_VERSION,
            scope,
            item,
            offset,
        }
    }

    pub fn validate(&self) -> Result<(), Error> {
        if self.version != COLLECTION_ANCHOR_VERSION {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
}

mod optional_decimal {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct Counter(#[serde(with = "crate::decimal")] u64);

    pub fn serialize<S: Serializer>(value: &Option<u64>, to: S) -> Result<S::Ok, S::Error> {
        value.map(Counter).serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<u64>, D::Error> {
        Ok(Option::<Counter>::deserialize(from)?.map(|counter| counter.0))
    }
}
