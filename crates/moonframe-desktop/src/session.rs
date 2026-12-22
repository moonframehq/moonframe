//! Versioned session checkpoints: which documents were open, in which views,
//! where. Nothing else can be written down.
//!
//! A checkpoint has no field for a path, label, content, client, grant,
//! permit, operation, mount or undo receipt, so restoring one cannot play,
//! read or send anything by itself. A host opts in by naming each provider
//! and view schema in a [`SessionPolicy`], which allows nothing by default.
use {
    crate::{
        CollectionAnchor, CollectionClient, CollectionState, ComponentId, Error, HostId, ObjectId,
        ObjectRef, ProviderId, identifiers, valid,
    },
    serde::{Deserialize, Serialize},
    std::collections::{BTreeMap, BTreeSet},
};

// keep-sorted start
mod apps;
mod file;
mod placement;
mod restore;
// keep-sorted end

pub use {
    apps::AppSessions,
    file::SessionFile,
    placement::SessionDisplay,
    restore::{Availability, RestoreHost, RestoredSession},
};

identifiers!(EntryId);

const FORMAT: &str = "moonframe.session";
/// The checkpoint version this build reads and writes.
pub const SESSION_VERSION: u16 = 1;
/// The view a window place from before sessions belongs to.
pub const MAIN_WINDOW_ID: &str = "main";
/// Most entries of each sort, and anchors of one view.
pub const MAX_SESSION_ENTRIES: usize = 256;
const MAX_FIELDS: usize = 32;
pub(crate) const MAX_SESSION_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderEntry {
    pub origin: HostId,
    pub provider: ProviderId,
}

impl ProviderEntry {
    pub fn of(object: &ObjectRef) -> Self {
        Self {
            origin: object.origin.clone(),
            provider: object.provider.clone(),
        }
    }
}

/// A document that was open. The reference conveys no authority, and its
/// owner is asked again before anything is read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentEntry {
    pub id: EntryId,
    pub object: ObjectRef,
}

/// Presentation state of a declared [`FieldKind`]. Free text has no form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewValue {
    // keep-sorted start
    Choice(String),
    Flag(bool),
    Number(#[serde(with = "crate::decimal")] u64),
    // keep-sorted end
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewEntry {
    pub id: EntryId,
    pub component: ComponentId,
    pub version: u16,
    pub document: Option<EntryId>,
    /// Ordered, opaque IDs the view's owner issued and resolves, such as tabs.
    #[serde(default)]
    pub anchors: Vec<ObjectId>,
    #[serde(default)]
    pub selected: Option<ObjectId>,
    /// An inert collection anchor. Never restore a selection from its offset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<CollectionAnchor>,
    #[serde(default)]
    pub state: BTreeMap<String, ViewValue>,
}

impl ViewEntry {
    /// Resolve only after the owner grants access again and the caller opens a
    /// fresh projection. An absent or replaced item leaves the view unselected.
    /// On Stale, reopen or refresh the projection before trying again.
    pub fn seek_selection(
        &self,
        client: &CollectionClient,
        current: &CollectionState,
    ) -> Result<Option<u64>, Error> {
        match &self.position {
            None => Ok(None),
            Some(anchor) => client.seek(&current.handle, current.revision, anchor),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowState {
    // keep-sorted start
    Fullscreen,
    Maximized,
    Windowed,
    // keep-sorted end
}

/// Logical pixels, as the host places windows.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Where a view's window was: the fields of the host's `window.json`. The
/// host fits it to the screens there are now. It says nothing about focus.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub view: EntryId,
    pub state: WindowState,
    pub frame: Frame,
    #[serde(default)]
    pub display: Option<ObjectId>,
    #[serde(default)]
    pub screen: Option<Frame>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    format: String,
    version: u16,
    #[serde(with = "crate::decimal")]
    pub(crate) revision: u64,
    pub providers: Vec<ProviderEntry>,
    pub documents: Vec<DocumentEntry>,
    pub views: Vec<ViewEntry>,
    pub placements: Vec<Placement>,
}

impl Default for Checkpoint {
    fn default() -> Self {
        Self {
            format: FORMAT.into(),
            version: SESSION_VERSION,
            revision: 0,
            providers: Vec::new(),
            documents: Vec::new(),
            views: Vec::new(),
            placements: Vec::new(),
        }
    }
}

impl Checkpoint {
    pub fn new() -> Self {
        Self::default()
    }

    /// The save this was read from, 0 for one never saved.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Add a document and, once, its provider.
    pub fn add_document(&mut self, id: EntryId, object: ObjectRef) {
        let provider = ProviderEntry::of(&object);
        if !self.providers.contains(&provider) {
            self.providers.push(provider);
        }
        self.documents.push(DocumentEntry { id, object });
    }

    /// Everything refers to something in it, once, within the limits.
    fn validate(&self) -> Result<(), Error> {
        if self.format != FORMAT || self.version != SESSION_VERSION {
            return Err(Error::Unsupported);
        }
        let providers = unique(self.providers.iter())?;
        let documents = unique(self.documents.iter().map(|entry| &entry.id))?;
        let views = unique(self.views.iter().map(|entry| &entry.id))?;
        unique(self.placements.iter().map(|entry| &entry.view))?;
        let complete = self
            .documents
            .iter()
            .all(|entry| providers.contains(&ProviderEntry::of(&entry.object)))
            && self.views.iter().all(|view| {
                view.document
                    .as_ref()
                    .is_none_or(|id| documents.contains(id))
                    && view
                        .selected
                        .as_ref()
                        .is_none_or(|id| view.anchors.contains(id))
                    && view.state.len() <= MAX_FIELDS
            })
            && self.placements.iter().all(|entry| {
                views.contains(&entry.view)
                    && real(&entry.frame)
                    && entry.screen.as_ref().is_none_or(real)
            });
        for view in &self.views {
            unique(view.anchors.iter())?;
            if let Some(anchor) = &view.position {
                anchor.validate()?;
            }
        }
        complete.then_some(()).ok_or(Error::Invalid)
    }

    pub(crate) fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|_| Error::Invalid)?;
        if bytes.len() > MAX_SESSION_BYTES {
            return Err(Error::TooLarge);
        }
        Ok(bytes)
    }
}

fn unique<T: Ord>(items: impl Iterator<Item = T>) -> Result<BTreeSet<T>, Error> {
    let mut seen = BTreeSet::new();
    for item in items {
        if seen.len() == MAX_SESSION_ENTRIES {
            return Err(Error::TooLarge);
        }
        if !seen.insert(item) {
            return Err(Error::Invalid);
        }
    }
    Ok(seen)
}

fn real(frame: &Frame) -> bool {
    [frame.x, frame.y, frame.width, frame.height]
        .iter()
        .all(|value| value.is_finite())
        && frame.width > 0.
        && frame.height > 0.
}

/// Read a checkpoint of this or an older version. Pure: the bytes it came
/// from stay as they are until the host saves.
///
/// Version 0 is the window place the hosts kept before sessions. It becomes
/// a [`Placement`] of the [`MAIN_WINDOW_ID`] view of component `window`.
/// A newer version is `Unsupported`, anything else unreadable `Invalid`.
pub fn migrate(bytes: &[u8]) -> Result<Checkpoint, Error> {
    if bytes.len() > MAX_SESSION_BYTES {
        return Err(Error::TooLarge);
    }
    #[derive(Deserialize)]
    struct Probe {
        format: Option<String>,
        version: Option<u64>,
    }
    let probe: Probe = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
    let checkpoint = match (probe.format.as_deref(), probe.version) {
        (None, None) => from_window(bytes)?,
        (Some(FORMAT), Some(version)) if version > u64::from(SESSION_VERSION) => {
            return Err(Error::Unsupported);
        },
        (Some(FORMAT), Some(version)) if version == u64::from(SESSION_VERSION) => {
            serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?
        },
        _ => return Err(Error::Invalid),
    };
    checkpoint.validate()?;
    Ok(checkpoint)
}

fn from_window(bytes: &[u8]) -> Result<Checkpoint, Error> {
    #[derive(Deserialize)]
    struct Window {
        state: WindowState,
        frame: Frame,
        display: Option<String>,
        screen: Option<Frame>,
    }
    let window: Window = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
    let id = EntryId::new(MAIN_WINDOW_ID)?;
    Ok(Checkpoint {
        views: vec![ViewEntry {
            id: id.clone(),
            component: ComponentId::new("window")?,
            version: 1,
            document: None,
            anchors: Vec::new(),
            selected: None,
            position: None,
            state: BTreeMap::new(),
        }],
        placements: vec![Placement {
            view: id,
            state: window.state,
            frame: window.frame,
            display: window.display.and_then(|id| ObjectId::new(id).ok()),
            screen: window.screen,
        }],
        ..Checkpoint::default()
    })
}

/// What a view may keep in one state field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldKind {
    // keep-sorted start
    /// One of these words.
    Choice(Vec<String>),
    Flag,
    Number,
    // keep-sorted end
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewSchema {
    pub component: ComponentId,
    pub version: u16,
    pub anchors: bool,
    pub fields: BTreeMap<String, FieldKind>,
}

impl ViewSchema {
    pub fn new(component: &str, version: u16) -> Result<Self, Error> {
        Ok(Self {
            component: ComponentId::new(component)?,
            version,
            anchors: false,
            fields: BTreeMap::new(),
        })
    }

    #[must_use]
    pub fn anchors(mut self) -> Self {
        self.anchors = true;
        self
    }

    #[must_use]
    pub fn field(mut self, name: &str, kind: FieldKind) -> Self {
        self.fields.insert(name.into(), kind);
        self
    }

    fn admits(&self, view: &ViewEntry) -> bool {
        view.version == self.version
            && (self.anchors || view.anchors.is_empty() && view.position.is_none())
            && view
                .state
                .iter()
                .all(|(name, value)| match (self.fields.get(name), value) {
                    (Some(FieldKind::Choice(words)), ViewValue::Choice(word)) => {
                        words.contains(word)
                    },
                    (Some(FieldKind::Flag), ViewValue::Flag(_))
                    | (Some(FieldKind::Number), ViewValue::Number(_)) => true,
                    _ => false,
                })
    }
}

/// What a host opted in. Empty by default, which keeps and restores nothing.
#[derive(Clone, Debug, Default)]
pub struct SessionPolicy {
    providers: BTreeSet<ProviderEntry>,
    views: BTreeMap<ComponentId, ViewSchema>,
}

impl SessionPolicy {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allow_provider(&mut self, origin: HostId, provider: ProviderId) {
        self.providers.insert(ProviderEntry { origin, provider });
    }

    /// Allow one version of a component's view.
    pub fn allow_view(&mut self, schema: ViewSchema) -> Result<(), Error> {
        let words = schema.fields.values().all(|kind| match kind {
            FieldKind::Choice(words) => words.iter().all(|word| valid(word)),
            FieldKind::Flag | FieldKind::Number => true,
        });
        if schema.version == 0
            || schema.fields.len() > MAX_FIELDS
            || !schema.fields.keys().all(|name| valid(name))
            || !words
        {
            return Err(Error::Invalid);
        }
        if self.views.contains_key(&schema.component) {
            return Err(Error::Conflict);
        }
        self.views.insert(schema.component.clone(), schema);
        Ok(())
    }

    fn allows(&self, provider: &ProviderEntry) -> bool {
        self.providers.contains(provider)
    }

    fn admits(&self, view: &ViewEntry) -> bool {
        self.views
            .get(&view.component)
            .is_some_and(|schema| schema.admits(view))
            && view.position.as_ref().is_none_or(|anchor| {
                self.allows(&ProviderEntry {
                    origin: anchor.scope.origin.clone(),
                    provider: anchor.scope.provider.clone(),
                })
            })
    }

    /// Refuse a checkpoint holding anything not opted in.
    fn check(&self, checkpoint: &Checkpoint) -> Result<(), Error> {
        if checkpoint.providers.iter().all(|entry| self.allows(entry))
            && checkpoint.views.iter().all(|view| self.admits(view))
        {
            Ok(())
        } else {
            Err(Error::Denied)
        }
    }
}
