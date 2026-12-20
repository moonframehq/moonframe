//! Opt-in user session. Only the host supplies manifests, identities and handlers.
use {
    crate::{
        AppCandidate, AppDescriptor, AppDirectory, AppId, AppIdentity, AppLease, AppPolicy, Choice,
        Client, CommandHandler, CommandId, Error, Grant, HostId, InputSpec, InstanceId, OwnerLease,
        ProviderId, Registry, Shelf, ShelfItem, ShelfItemId, ShelfOwner, ShelfState, files,
    },
    std::{
        collections::BTreeMap,
        path::{Component, Path, PathBuf},
        sync::Arc,
    },
};

struct Installed {
    identity: AppIdentity,
    manifest: AppDescriptor,
    root: Option<PathBuf>,
}

impl Installed {
    fn verify(&self) -> Result<(), Error> {
        let Some(root) = &self.root else {
            return Ok(());
        };
        let mut file = open_manifest(root)?;
        let bytes = files::read(&mut file, 64 * 1024)?;
        let found: AppDescriptor = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
        if found != self.manifest {
            return Err(Error::Denied);
        }
        Ok(())
    }
}

// Anchor the lookup to the configured directory even if it is renamed.
// Walk the canonical parent path without accepting replacement links.
#[cfg(unix)]
fn open_manifest(root: &Path) -> Result<std::fs::File, Error> {
    use rustix::fs::{Mode, OFlags, open, openat};
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let dir_flags = flags | OFlags::DIRECTORY;
    let mut dir = open("/", dir_flags, Mode::empty()).map_err(|_| Error::Denied)?;
    for component in root.components().skip(1) {
        let Component::Normal(name) = component else {
            return Err(Error::Invalid);
        };
        dir = openat(&dir, name, dir_flags, Mode::empty()).map_err(|_| Error::Denied)?;
    }
    let file = std::fs::File::from(
        openat(&dir, "desktop.json", flags, Mode::empty()).map_err(|_| Error::Denied)?,
    );
    if !file.metadata().map_err(files::code)?.is_file() {
        return Err(Error::Denied);
    }
    Ok(file)
}

#[cfg(not(unix))]
fn open_manifest(root: &Path) -> Result<std::fs::File, Error> {
    if !root.symlink_metadata().map_err(files::code)?.is_dir()
        || root.canonicalize().map_err(files::code)? != root
    {
        return Err(Error::Denied);
    }
    files::open(&root.join("desktop.json"))?.ok_or(Error::Unavailable)
}

/// One trusted host worker owns this runtime for one signed-in user. Constructing
/// it opts in. There is no default catalog, ambient connection or process launch.
/// Pass only a bound client to guests. Cloned shelf and directory handles are
/// privileged host adapters. Register through this owner for lifecycle cleanup.
pub struct DesktopRuntime {
    policy: AppPolicy,
    directory: AppDirectory,
    shelf: Shelf,
    installed: BTreeMap<AppId, Installed>,
    running: BTreeMap<InstanceId, AppLease>,
    owners: BTreeMap<(HostId, ProviderId), OwnerLease>,
    search_session: uuid::Uuid,
    closed: bool,
}

impl DesktopRuntime {
    pub fn new(policy: AppPolicy) -> Self {
        Self {
            directory: AppDirectory::new(Registry::new(), policy.clone()),
            policy,
            shelf: Shelf::new(),
            installed: BTreeMap::new(),
            running: BTreeMap::new(),
            owners: BTreeMap::new(),
            search_session: uuid::Uuid::new_v4(),
            closed: false,
        }
    }

    pub fn registry(&self) -> &Registry {
        self.directory.registry()
    }

    pub fn directory(&self) -> &AppDirectory {
        &self.directory
    }

    pub fn shelf(&self) -> &Shelf {
        &self.shelf
    }

    pub(crate) fn search_session(&self) -> uuid::Uuid {
        self.search_session
    }

    pub(crate) fn search_title(&self, app: &AppId) -> Result<&str, Error> {
        let installed = self.installed.get(app).ok_or(Error::Denied)?;
        installed.verify()?;
        Ok(&installed.manifest.title)
    }

    pub(crate) fn active(&self) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Unavailable);
        }
        Ok(())
    }

    /// Admit a bundled manifest supplied directly by the trusted host.
    pub fn install(&mut self, identity: AppIdentity, manifest: AppDescriptor) -> Result<(), Error> {
        self.admit(Installed {
            identity,
            manifest,
            root: None,
        })
    }

    /// Discover one configured installation. Only read desktop.json, never an
    /// entry point. The expected declaration and identity come independently
    /// from trusted host configuration. No paths are accepted from guests.
    pub fn install_root(
        &mut self,
        identity: AppIdentity,
        root: &Path,
        expected: &AppDescriptor,
    ) -> Result<(), Error> {
        self.active()?;
        self.policy.check(&identity, expected)?;
        if !root.is_absolute() || root.components().any(|c| c == Component::ParentDir) {
            return Err(Error::Invalid);
        }
        let parent = root
            .parent()
            .ok_or(Error::Invalid)?
            .canonicalize()
            .map_err(files::code)?;
        let root = parent.join(root.file_name().ok_or(Error::Invalid)?);
        self.admit(Installed {
            identity,
            manifest: expected.clone(),
            root: Some(root),
        })
    }

    fn admit(&mut self, app: Installed) -> Result<(), Error> {
        self.active()?;
        self.policy.check(&app.identity, &app.manifest)?;
        if self.installed.contains_key(&app.manifest.app) {
            return Err(Error::Conflict);
        }
        app.verify()?;
        self.installed.insert(app.manifest.app.clone(), app);
        Ok(())
    }

    /// Snapshot of admitted installations in app ID order, including stopped apps.
    pub fn installed(&self) -> Vec<AppDescriptor> {
        self.installed
            .values()
            .map(|app| app.manifest.clone())
            .collect()
    }

    /// Attach a host-paired receiver. A fresh instance prevents a late exit
    /// event from stopping a subsequent launch of the same application.
    pub fn start(
        &mut self,
        app: &AppId,
        handlers: BTreeMap<CommandId, Arc<dyn CommandHandler>>,
    ) -> Result<InstanceId, Error> {
        self.active()?;
        let installed = self.installed.get(app).ok_or(Error::Denied)?;
        installed.verify()?;
        let instance = InstanceId::random();
        let lease = self.directory.register(
            instance.as_str(),
            installed.identity.clone(),
            installed.manifest.clone(),
            handlers,
        )?;
        self.running.insert(instance.clone(), lease);
        Ok(instance)
    }

    // Only a running instance of the pinned installation can receive a
    // session. Directory registrations alone do not establish ownership.
    pub(crate) fn session_generation(
        &self,
        app: &AppId,
        identity: &AppIdentity,
        instance: &InstanceId,
    ) -> Result<u64, Error> {
        self.active()?;
        let lease = self.running.get(instance).ok_or(Error::Unavailable)?;
        let installed = self.installed.get(app).ok_or(Error::Denied)?;
        if lease.app() != app || &installed.identity != identity {
            return Err(Error::Denied);
        }
        Ok(lease.generation())
    }

    /// Rotate targets atomically. Loss of a pinned manifest disconnects the
    /// receiver. An incomplete handler set leaves a verified receiver intact.
    pub fn reload(
        &mut self,
        instance: &InstanceId,
        handlers: BTreeMap<CommandId, Arc<dyn CommandHandler>>,
    ) -> Result<(), Error> {
        self.active()?;
        let lease = self.running.get_mut(instance).ok_or(Error::Stale)?;
        let installed = self.installed.get(lease.app()).ok_or(Error::Denied)?;
        if let Err(error) = installed.verify() {
            self.running.remove(instance);
            return Err(error);
        }
        lease.reload(installed.manifest.clone(), handlers)
    }

    /// Call on child exit, connection loss or explicit stop.
    pub fn stop(&mut self, instance: &InstanceId) -> Result<(), Error> {
        self.running.remove(instance).ok_or(Error::Stale)?;
        Ok(())
    }

    pub fn register_owner(
        &mut self,
        origin: HostId,
        provider: ProviderId,
        owner: Arc<dyn ShelfOwner>,
    ) -> Result<(), Error> {
        self.active()?;
        let lease = self
            .shelf
            .register_owner(origin.clone(), provider.clone(), owner)?;
        self.owners.insert((origin, provider), lease);
        Ok(())
    }

    pub fn unregister_owner(
        &mut self,
        origin: &HostId,
        provider: &ProviderId,
    ) -> Result<(), Error> {
        self.owners
            .remove(&(origin.clone(), provider.clone()))
            .ok_or(Error::Stale)?;
        Ok(())
    }

    fn selection(&self, id: &ShelfItemId) -> Result<ShelfItem, Error> {
        self.active()?;
        let item = self.shelf.get(id)?;
        match item.state {
            ShelfState::Active => Ok(item),
            ShelfState::Revoked => Err(Error::Denied),
            ShelfState::Expired => Err(Error::Stale),
            ShelfState::Offline => Err(Error::Unavailable),
        }
    }

    /// Metadata only. Neither resolves the owner nor issues authority.
    pub fn choose(&self, id: &ShelfItemId, command: &CommandId) -> Result<Choice, Error> {
        let item = self.selection(id)?;
        self.directory
            .choose_any(&item.object.kind, &item.representations, command)
    }

    /// Authorize the current revision on an explicit host action. Use
    /// [Self::offer_checked] for a selection retained across a UI round trip.
    pub fn offer(
        &self,
        client: &Client,
        id: &ShelfItemId,
        chosen: &AppCandidate,
    ) -> Result<Grant, Error> {
        self.authorize(client, self.selection(id)?, chosen)
    }

    /// Reject a changed selection and any stale or substituted receiver.
    pub fn offer_checked(
        &self,
        client: &Client,
        shown: &ShelfItem,
        chosen: &AppCandidate,
    ) -> Result<Grant, Error> {
        let item = self.selection(&shown.id)?;
        if &item != shown {
            return Err(Error::Stale);
        }
        self.authorize(client, item, chosen)
    }

    fn authorize(
        &self,
        client: &Client,
        item: ShelfItem,
        chosen: &AppCandidate,
    ) -> Result<Grant, Error> {
        let InputSpec::One {
            kind,
            representation,
        } = &chosen.offer.spec.input
        else {
            return Err(Error::Unsupported);
        };
        if kind != &item.object.kind || !item.representations.contains(representation) {
            return Err(Error::Unsupported);
        }
        if !self.registry().owns(client) {
            return Err(Error::Denied);
        }
        if !self.running.contains_key(&chosen.instance) || !self.directory.matches_candidate(chosen)
        {
            return Err(Error::Stale);
        }
        let (resolved, token) = self.shelf.resolve_checked(&item.id)?;
        if resolved.object != item.object {
            return Err(Error::Stale);
        }
        if !resolved
            .description
            .representations
            .contains(representation)
        {
            return Err(Error::Unsupported);
        }
        let grant = self.directory.offer_to(
            client,
            &chosen.offer.target,
            resolved.object,
            resolved.source,
        )?;
        self.shelf.verify_unchanged(&token)?;
        grant.bind_selection(token);
        Ok(grant)
    }

    /// Terminal and idempotent. Host-owned processes must be reaped by the host.
    pub fn shutdown(&mut self) {
        self.closed = true;
        self.running.clear();
        self.owners.clear();
        self.installed.clear();
    }
}

impl Drop for DesktopRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}
