//! Connected component descriptors, exports and authorized mounts.
//!
//! An owner exports a versioned component bound to one active preview session.
//! A trusted host mounts views against that export with an explicit command
//! policy (intersected with the export's spec). Opening a view never grants
//! file access, raw capture, VM transfer or recorder privileges.
use {
    crate::{
        Error, InstanceId, OperationId, Sequence, identifiers, lock,
        subscription::{MountState, SharedExport, TransportSubscription},
        valid,
    },
    serde::{Deserialize, Serialize},
    std::{
        collections::{BTreeMap, BTreeSet},
        ops::RangeInclusive,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    },
    uuid::Uuid,
};

mod local;
pub use local::{LocalCommand, LocalComponent, LocalUpdate, LocalValue};

identifiers!(ComponentId, ExportId, MountId);

/// Schema version supported by the bundled v1 player transport presentation.
pub const PLAYER_TRANSPORT_VERSION: u16 = 1;
pub const PLAYER_TRANSPORT_ID: &str = "player.transport";

const MAX_FIELDS: usize = 32;
const MAX_COMMANDS: usize = 16;
const MAX_MOUNTS_PER_EXPORT: usize = 64;

/// Bounded layout hints declared by a connected component.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeConstraints {
    pub min_width: u16,
    pub min_height: u16,
    pub default_width: u16,
    pub default_height: u16,
    pub max_width: Option<u16>,
    pub max_height: Option<u16>,
}

impl SizeConstraints {
    pub fn validate(&self) -> Result<(), Error> {
        if self.min_width == 0
            || self.min_height == 0
            || self.default_width < self.min_width
            || self.default_height < self.min_height
            || self.max_width.is_some_and(|max| max < self.default_width)
            || self.max_height.is_some_and(|max| max < self.default_height)
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}

/// Public read-only state schema advertised by an exported component.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateSchema {
    pub name: String,
    pub version: u16,
    pub fields: Vec<String>,
}

impl StateSchema {
    pub fn validate(&self) -> Result<(), Error> {
        if self.version == 0
            || !valid(&self.name)
            || self.fields.is_empty()
            || self.fields.len() > MAX_FIELDS
        {
            return Err(Error::Invalid);
        }
        let mut seen = BTreeSet::new();
        for field in &self.fields {
            if !valid(field) || !seen.insert(field.as_str()) {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }
}

/// Public transport commands a component descriptor or mount policy may allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportCommandKind {
    // keep-sorted start
    Pause,
    Resume,
    Seek,
    Stop,
    // keep-sorted end
}

impl TransportCommandKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::Seek => "seek",
            Self::Stop => "stop",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pause" => Some(Self::Pause),
            "resume" => Some(Self::Resume),
            "seek" => Some(Self::Seek),
            "stop" => Some(Self::Stop),
            _ => None,
        }
    }
}

/// Authorized transport command sent from a mounted view to the owning player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum TransportCommand {
    // keep-sorted start
    Pause,
    Resume,
    Seek { frame: u64 },
    Stop,
    // keep-sorted end
}

impl TransportCommand {
    pub const fn kind(self) -> TransportCommandKind {
        match self {
            Self::Pause => TransportCommandKind::Pause,
            Self::Resume => TransportCommandKind::Resume,
            Self::Seek { .. } => TransportCommandKind::Seek,
            Self::Stop => TransportCommandKind::Stop,
        }
    }
}

/// Static descriptor for an exported connected component.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentSpec<K = TransportCommandKind> {
    pub id: ComponentId,
    pub version: u16,
    pub title_key: String,
    pub size: SizeConstraints,
    pub state_schema: StateSchema,
    pub commands: Vec<K>,
}

impl ComponentSpec {
    pub fn player_transport() -> Self {
        Self {
            id: ComponentId(PLAYER_TRANSPORT_ID.into()),
            version: PLAYER_TRANSPORT_VERSION,
            title_key: "player.transport".into(),
            size: SizeConstraints {
                min_width: 280,
                min_height: 160,
                default_width: 360,
                default_height: 180,
                max_width: Some(640),
                max_height: Some(320),
            },
            state_schema: StateSchema {
                name: PLAYER_TRANSPORT_ID.into(),
                version: PLAYER_TRANSPORT_VERSION,
                fields: vec![
                    "state".into(),
                    "position".into(),
                    "duration".into(),
                    "sample_rate".into(),
                    "op".into(),
                    "seq".into(),
                ],
            },
            commands: vec![
                TransportCommandKind::Pause,
                TransportCommandKind::Resume,
                TransportCommandKind::Seek,
                TransportCommandKind::Stop,
            ],
        }
    }
}

impl<K: Copy + Ord> ComponentSpec<K> {
    pub fn validate(&self) -> Result<(), Error> {
        if self.version == 0 || !valid(&self.title_key) || self.commands.len() > MAX_COMMANDS {
            return Err(Error::Invalid);
        }
        self.size.validate()?;
        self.state_schema.validate()?;
        let mut seen = BTreeSet::new();
        for &command in &self.commands {
            if !seen.insert(command) {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }
}

/// Public transport state published to mounted views.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportState {
    // keep-sorted start
    Cancelled,
    Completed,
    Failed,
    Idle,
    Paused,
    Playing,
    Unavailable,
    Unknown,
    // keep-sorted end
}

impl TransportState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cancelled => "cancelled",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Idle => "idle",
            Self::Paused => "paused",
            Self::Playing => "playing",
            Self::Unavailable => "unavailable",
            Self::Unknown => "unknown",
        }
    }

    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled | Self::Failed)
    }
}

/// Read-only transport projection shared across all views of one preview.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransportSnapshot {
    pub op: OperationId,
    #[serde(with = "crate::decimal")]
    pub seq: Sequence,
    pub version: u16,
    pub state: TransportState,
    pub position_frames: u64,
    pub total_frames: u64,
    pub sample_rate: u32,
    pub code: Option<Error>,
}

impl TransportSnapshot {
    pub fn initial(
        op: OperationId,
        version: u16,
        state: TransportState,
        position_frames: u64,
        total_frames: u64,
        sample_rate: u32,
    ) -> Self {
        Self {
            op,
            seq: 1,
            version,
            state,
            position_frames: position_frames.min(total_frames),
            total_frames,
            sample_rate,
            code: None,
        }
    }

    pub fn progress_permille(&self) -> u16 {
        if self.total_frames == 0 {
            return 0;
        }
        let clamped = self.position_frames.min(self.total_frames);
        ((clamped.saturating_mul(1000)) / self.total_frames).min(1000) as u16
    }

    pub fn unavailable(op: OperationId, version: u16, code: Error) -> Self {
        Self {
            op,
            seq: 1,
            version,
            state: TransportState::Unavailable,
            position_frames: 0,
            total_frames: 0,
            sample_rate: 0,
            code: Some(code),
        }
    }
}

/// Owner-side transport implementation bound to one preview session.
/// All calls run on a worker thread, never on the UI thread.
pub trait TransportController: Send + Sync {
    fn snapshot(&self) -> TransportSnapshot;
    fn control(&self, command: TransportCommand) -> Result<TransportSnapshot, Error>;
}

/// Host policy supplied when mounting a connected component into a viewer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountBinding<K = TransportCommandKind> {
    pub viewer: InstanceId,
    pub allowed_commands: BTreeSet<K>,
    pub supported_versions: RangeInclusive<u16>,
    pub visible: bool,
}

impl MountBinding {
    pub fn read_only(viewer: &str) -> Result<Self, Error> {
        Ok(Self {
            viewer: InstanceId::new(viewer)?,
            allowed_commands: BTreeSet::new(),
            supported_versions: PLAYER_TRANSPORT_VERSION..=PLAYER_TRANSPORT_VERSION,
            visible: true,
        })
    }
}

impl<K: Ord> MountBinding<K> {
    pub fn controlled(viewer: &str, commands: impl IntoIterator<Item = K>) -> Result<Self, Error> {
        Ok(Self {
            viewer: InstanceId::new(viewer)?,
            allowed_commands: commands.into_iter().collect(),
            supported_versions: PLAYER_TRANSPORT_VERSION..=PLAYER_TRANSPORT_VERSION,
            visible: true,
        })
    }

    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub fn with_versions(mut self, versions: RangeInclusive<u16>) -> Self {
        self.supported_versions = versions;
        self
    }
}

struct ExportEntry {
    owner: InstanceId,
    spec: ComponentSpec,
    op: OperationId,
    shared: Arc<SharedExport>,
    controller: Arc<dyn TransportController>,
}

struct RegistryStore {
    exports: BTreeMap<ExportId, ExportEntry>,
    mounts: BTreeMap<MountId, (ExportId, Arc<MountState>)>,
}

/// Host-owned registry of live connected component exports and mounts.
#[derive(Clone)]
pub struct ComponentRegistry(Arc<Mutex<RegistryStore>>);

impl Default for ComponentRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ComponentRegistry {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(RegistryStore {
            exports: BTreeMap::new(),
            mounts: BTreeMap::new(),
        })))
    }

    /// Register one live component export bound to a single preview session.
    /// Dropping the returned lease revokes all mounts without starting playback.
    pub fn export(
        &self,
        owner: &str,
        spec: ComponentSpec,
        op: OperationId,
        controller: Arc<dyn TransportController>,
    ) -> Result<ComponentExport, Error> {
        spec.validate()?;
        let owner = InstanceId::new(owner)?;
        let mut initial = controller.snapshot();
        if initial.op != op {
            return Err(Error::Invalid);
        }
        initial.version = spec.version;
        initial.seq = initial.seq.max(1);
        let export_id = ExportId(Uuid::new_v4().to_string());
        let shared = SharedExport::new(initial);
        let mut store = lock(&self.0);
        if store
            .exports
            .values()
            .any(|entry| entry.owner == owner && entry.spec.id == spec.id && entry.op == op)
        {
            return Err(Error::Conflict);
        }
        store.exports.insert(export_id.clone(), ExportEntry {
            owner,
            spec: spec.clone(),
            op,
            shared: shared.clone(),
            controller,
        });
        Ok(ComponentExport {
            registry: self.0.clone(),
            id: export_id,
            spec,
            shared,
            closed: AtomicBool::new(false),
        })
    }

    /// Mount an exported component into a viewer under an explicit host policy.
    /// An unsupported component version still mounts as a safe read-only
    /// unavailable view unless the caller checks compatibility first.
    pub fn mount(
        &self,
        export: &ComponentExport,
        binding: MountBinding,
    ) -> Result<MountedComponent, Error> {
        if !Arc::ptr_eq(&self.0, &export.registry) {
            return Err(Error::Denied);
        }
        let mut store = lock(&self.0);
        let entry = store.exports.get(&export.id).ok_or(Error::Unavailable)?;
        let active_for_export = store
            .mounts
            .values()
            .filter(|(eid, _)| *eid == export.id)
            .count();
        if active_for_export >= MAX_MOUNTS_PER_EXPORT {
            return Err(Error::Busy);
        }
        let compatible = binding.supported_versions.contains(&entry.spec.version);
        let allowed_commands: BTreeSet<TransportCommandKind> = if compatible {
            entry
                .spec
                .commands
                .iter()
                .copied()
                .filter(|cmd| binding.allowed_commands.contains(cmd))
                .collect()
        } else {
            BTreeSet::new()
        };
        let mount_id = MountId(Uuid::new_v4().to_string());
        let mount_state =
            MountState::new(binding.visible, compatible, entry.op, entry.spec.version);
        entry.shared.attach(&mount_state);
        let spec = entry.spec.clone();
        let shared = entry.shared.clone();
        let controller = entry.controller.clone();
        store
            .mounts
            .insert(mount_id.clone(), (export.id.clone(), mount_state.clone()));
        Ok(MountedComponent {
            registry: self.0.clone(),
            export_id: export.id.clone(),
            id: mount_id,
            viewer: binding.viewer,
            spec,
            allowed_commands,
            compatible,
            shared,
            mount: mount_state,
            controller,
        })
    }

    /// Explicitly revoke one mounted view without affecting sibling views or audio.
    pub fn revoke_mount(&self, id: &MountId) -> bool {
        let mut store = lock(&self.0);
        let Some((export_id, mount)) = store.mounts.remove(id) else {
            return false;
        };
        if let Some(entry) = store.exports.get(&export_id) {
            entry.shared.detach(&mount);
        }
        mount.revoke();
        true
    }

    pub fn active_mount_count(&self, export: &ComponentExport) -> usize {
        lock(&self.0)
            .mounts
            .values()
            .filter(|(eid, _)| *eid == export.id)
            .count()
    }
}

/// Owner lease for one exported connected component.
/// Dropping it revokes all mounts and wakes subscribers with Unavailable.
pub struct ComponentExport {
    registry: Arc<Mutex<RegistryStore>>,
    id: ExportId,
    spec: ComponentSpec,
    shared: Arc<SharedExport>,
    closed: AtomicBool,
}

impl ComponentExport {
    pub fn id(&self) -> &ExportId {
        &self.id
    }

    pub fn spec(&self) -> &ComponentSpec {
        &self.spec
    }

    pub fn snapshot(&self) -> TransportSnapshot {
        self.shared.snapshot()
    }

    /// Publish a newer transport state to all visible mounts (coalesced).
    pub fn publish(&self, snapshot: TransportSnapshot) -> Option<TransportSnapshot> {
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        self.shared.publish(snapshot)
    }

    /// Mark the export as disconnected (`Unknown`) after owner loss, without
    /// replaying or restarting playback.
    pub fn disconnect(&self) {
        self.shared.disconnect();
        self.close_internal(false);
    }

    /// Explicitly revoke this export and all mounts attached to it.
    pub fn revoke(self) {
        drop(self);
    }

    fn close_internal(&self, revoke: bool) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let mut store = lock(&self.registry);
        store.exports.remove(&self.id);
        let mut detached = Vec::new();
        store.mounts.retain(|_, (eid, mount)| {
            if *eid == self.id {
                detached.push(mount.clone());
                false
            } else {
                true
            }
        });
        drop(store);
        for mount in detached {
            self.shared.detach(&mount);
            if revoke {
                mount.revoke();
            } else {
                mount.unmount();
            }
        }
        self.shared.close();
    }
}

impl Drop for ComponentExport {
    fn drop(&mut self) {
        self.close_internal(true);
    }
}

/// One host-mounted instance of a connected component for a specific viewer.
/// Dropping it unmounts cleanly without interrupting playback or sibling views.
pub struct MountedComponent {
    registry: Arc<Mutex<RegistryStore>>,
    export_id: ExportId,
    id: MountId,
    viewer: InstanceId,
    spec: ComponentSpec,
    allowed_commands: BTreeSet<TransportCommandKind>,
    compatible: bool,
    shared: Arc<SharedExport>,
    mount: Arc<MountState>,
    controller: Arc<dyn TransportController>,
}

impl MountedComponent {
    pub fn id(&self) -> &MountId {
        &self.id
    }

    pub fn export_id(&self) -> &ExportId {
        &self.export_id
    }

    pub fn viewer(&self) -> &InstanceId {
        &self.viewer
    }

    pub fn spec(&self) -> &ComponentSpec {
        &self.spec
    }

    pub fn is_compatible(&self) -> bool {
        self.compatible
    }

    pub fn allowed_commands(&self) -> &BTreeSet<TransportCommandKind> {
        &self.allowed_commands
    }

    pub fn is_active(&self) -> bool {
        self.mount.is_active() && self.shared.is_open()
    }

    pub fn set_visible(&self, visible: bool) {
        self.mount.set_visible(visible, &self.shared);
    }

    pub fn is_visible(&self) -> bool {
        self.mount.is_visible()
    }

    pub fn snapshot(&self) -> Result<TransportSnapshot, Error> {
        if !self.mount.is_active() {
            return Err(Error::Unavailable);
        }
        if !self.compatible {
            return Ok(self.mount.unavailable_snapshot(Error::Unsupported));
        }
        Ok(self.shared.snapshot())
    }

    pub fn subscribe(&self, after: Sequence) -> Result<TransportSubscription, Error> {
        if !self.mount.is_active() {
            return Err(Error::Unavailable);
        }
        Ok(TransportSubscription::new(
            self.shared.clone(),
            self.mount.clone(),
            after,
        ))
    }

    /// Execute an authorized transport command through the owning controller
    /// and fan out the resulting snapshot to all visible mounts.
    pub fn send(&self, command: TransportCommand) -> Result<TransportSnapshot, Error> {
        if !self.compatible {
            return Err(Error::Unsupported);
        }
        if !self.mount.is_active() || !self.shared.is_open() {
            return Err(Error::Unavailable);
        }
        if !self.allowed_commands.contains(&command.kind()) {
            return Err(Error::Denied);
        }
        let before = self.shared.snapshot();
        if before.state.is_terminal() || before.state == TransportState::Unknown {
            return Err(Error::Unavailable);
        }
        // Never hold the registry or snapshot lock across a controller callback.
        let next = self.controller.control(command)?;
        if next.op != before.op {
            return Err(Error::Invalid);
        }
        if !self.is_active() {
            return Err(Error::Unavailable);
        }
        Ok(self
            .shared
            .publish_if_current(next, Some(before.seq))
            .unwrap_or_else(|| self.shared.snapshot()))
    }

    /// Unmount this view explicitly. Playback and sibling views continue untouched.
    pub fn unmount(self) {
        drop(self);
    }
}

impl Drop for MountedComponent {
    fn drop(&mut self) {
        let mut store = lock(&self.registry);
        store.mounts.remove(&self.id);
        drop(store);
        self.shared.detach(&self.mount);
        self.mount.unmount();
    }
}
