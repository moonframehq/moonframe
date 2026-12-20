//! Host-scoped application registration, authenticated peer admission,
//! deterministic candidate discovery, explicit player choice and shortcuts.
//!
//! No descriptor or serialized ID confers permission to read a file or launch
//! a process. Only the trusted host admits receivers and mints recipient-bound
//! grants via [`AppDirectory::offer_to`].
use {
    crate::{
        ChangeGuard, ChangeListeners, Client, CommandHandler, CommandId, CommandRef, CommandSpec,
        Error, Grant, InputSpec, InstanceId, Kind, ObjectId, ObjectRef, ObjectSource, Offer,
        Registration, Registry, Scope, identifiers, lock, valid, valid_label, valid_media_type,
    },
    serde::{Deserialize, Serialize},
    std::{
        collections::{BTreeMap, BTreeSet},
        sync::{Arc, Mutex},
    },
};

identifiers!(AppId);

const MAX_COMMANDS_PER_APP: usize = 64;

/// Host-verified identity of a registering receiver.
///
/// A raw socket path, process name or shared Unix user is never sufficient to
/// admit an independently launched receiver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AppIdentity {
    /// Host-launched helper paired on a private inherited channel or handle.
    TrustedChild,
    /// Independently launched receiver authenticated by package ID and digest.
    AuthenticatedPackage { package: String, digest: String },
}

impl AppIdentity {
    fn validate(&self) -> Result<(), Error> {
        match self {
            Self::TrustedChild => Ok(()),
            Self::AuthenticatedPackage { package, digest } => {
                if !valid(package) || !valid_digest(digest) {
                    return Err(Error::Invalid);
                }
                Ok(())
            },
        }
    }
}

fn valid_digest(value: &str) -> bool {
    (16..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b":-".contains(&b))
}

/// Static application declaration validated at load and intersected with host policy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppDescriptor {
    pub app: AppId,
    pub title: String,
    pub commands: Vec<CommandSpec>,
}

impl AppDescriptor {
    pub fn validate(&self) -> Result<(), Error> {
        if !valid_label(&self.title)
            || self.commands.is_empty()
            || self.commands.len() > MAX_COMMANDS_PER_APP
        {
            return Err(Error::Invalid);
        }
        let mut seen = BTreeSet::new();
        for spec in &self.commands {
            if spec.scope != Scope::App || !valid(&spec.title_key) {
                return Err(Error::Invalid);
            }
            if !seen.insert(&spec.id) {
                return Err(Error::Conflict);
            }
            if let InputSpec::One {
                kind,
                representation,
            } = &spec.input
            {
                if !valid_media_type(representation) {
                    return Err(Error::Invalid);
                }
                // Match Registry::install's v1 supported command input contract
                // before mutating anything so reload can fail atomically.
                if kind.as_str() != "audio" || representation != "audio/wav" {
                    return Err(Error::Unsupported);
                }
            }
        }
        Ok(())
    }
}

/// Host admission policy intersected with every registering app descriptor.
#[derive(Clone, Debug, Default)]
pub struct AppPolicy {
    allow_trusted_children: bool,
    allowed_packages: BTreeMap<String, String>,
    allowed_commands: BTreeSet<CommandId>,
    allowed_representations: BTreeSet<String>,
}

impl AppPolicy {
    /// Admit only host-spawned child helpers on private channels.
    pub fn trusted_children() -> Self {
        Self {
            allow_trusted_children: true,
            ..Self::default()
        }
    }

    /// Also allow or deny host-spawned child helpers.
    pub fn with_trusted_children(mut self, allow: bool) -> Self {
        self.allow_trusted_children = allow;
        self
    }

    /// Admit an independently launched package matching exact package ID and digest.
    pub fn allow_package(
        mut self,
        package: impl Into<String>,
        digest: impl Into<String>,
    ) -> Result<Self, Error> {
        let package = package.into();
        let digest = digest.into();
        AppIdentity::AuthenticatedPackage {
            package: package.clone(),
            digest: digest.clone(),
        }
        .validate()?;
        self.allowed_packages.insert(package, digest);
        Ok(self)
    }

    /// Restrict admissible commands to an explicit allowlist.
    pub fn allow_command(mut self, command: CommandId) -> Self {
        self.allowed_commands.insert(command);
        self
    }

    /// Restrict admissible input representations to an explicit allowlist.
    pub fn allow_representation(
        mut self,
        representation: impl Into<String>,
    ) -> Result<Self, Error> {
        let representation = representation.into();
        if !valid_media_type(&representation) {
            return Err(Error::Invalid);
        }
        self.allowed_representations.insert(representation);
        Ok(self)
    }

    pub fn check(&self, identity: &AppIdentity, descriptor: &AppDescriptor) -> Result<(), Error> {
        identity.validate()?;
        descriptor.validate()?;
        match identity {
            AppIdentity::TrustedChild => {
                if !self.allow_trusted_children {
                    return Err(Error::Denied);
                }
            },
            AppIdentity::AuthenticatedPackage { package, digest } => {
                if self.allowed_packages.get(package) != Some(digest) {
                    return Err(Error::Denied);
                }
            },
        }
        for spec in &descriptor.commands {
            if !self.allowed_commands.is_empty() && !self.allowed_commands.contains(&spec.id) {
                return Err(Error::Denied);
            }
            if let InputSpec::One { representation, .. } = &spec.input
                && !self.allowed_representations.is_empty()
                && !self.allowed_representations.contains(representation)
            {
                return Err(Error::Denied);
            }
        }
        Ok(())
    }
}

/// One eligible registered receiver discovered for a command/object match.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppCandidate {
    pub app: AppId,
    pub app_title: String,
    pub instance: InstanceId,
    pub offer: Offer,
}

/// Resolution result when choosing among eligible registered receivers.
///
/// Multiple eligible receivers require an explicit choice or a saved
/// preference; a receiver is never inferred from window focus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    None,
    Single(AppCandidate),
    Preferred {
        chosen: AppCandidate,
        alternatives: Vec<AppCandidate>,
    },
    Ambiguous(Vec<AppCandidate>),
}

/// Durable shortcut identity. Resolved to a live instance on each use.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shortcut {
    pub app: AppId,
    pub command: CommandId,
    pub document: Option<ObjectId>,
}

struct RegisteredCommand {
    registration: Arc<Registration>,
    spec: CommandSpec,
    enabled: bool,
}

struct AppRecord {
    app: AppId,
    title: String,
    identity: AppIdentity,
    generation: u64,
    commands: BTreeMap<CommandId, RegisteredCommand>,
}

type PreferenceKey = (Kind, String, CommandId);

struct DirectoryState {
    apps: BTreeMap<InstanceId, AppRecord>,
    preferences: BTreeMap<PreferenceKey, AppId>,
    next_generation: u64,
}

struct DirectoryShared {
    registry: Registry,
    policy: AppPolicy,
    state: Mutex<DirectoryState>,
    listeners: Arc<Mutex<ChangeListeners>>,
}

/// Host-scoped directory of registered applications and explicit receiver choices.
#[derive(Clone)]
pub struct AppDirectory(Arc<DirectoryShared>);

impl AppDirectory {
    pub fn new(registry: Registry, policy: AppPolicy) -> Self {
        Self(Arc::new(DirectoryShared {
            registry,
            policy,
            state: Mutex::new(DirectoryState {
                apps: BTreeMap::new(),
                preferences: BTreeMap::new(),
                next_generation: 0,
            }),
            listeners: Arc::default(),
        }))
    }

    pub fn registry(&self) -> &Registry {
        &self.0.registry
    }

    /// Subscribe to directory changes (registration, reload, disconnect,
    /// availability and preference updates). Callbacks run outside locks.
    pub fn on_change(&self, notify: Arc<dyn Fn() + Send + Sync>) -> ChangeGuard {
        ChangeListeners::subscribe(&self.0.listeners, notify)
    }

    /// Validate identity, descriptor and handlers, then install all commands
    /// atomically into the host registry. Drop the returned [`AppLease`] on
    /// unload or disconnect to expire the registration.
    pub fn register(
        &self,
        instance: &str,
        identity: AppIdentity,
        descriptor: AppDescriptor,
        handlers: BTreeMap<CommandId, Arc<dyn CommandHandler>>,
    ) -> Result<AppLease, Error> {
        let instance = InstanceId::new(instance)?;
        validate_registration(&self.0.policy, &identity, &descriptor, &handlers)?;
        let generation = {
            let mut state = lock(&self.0.state);
            if state.apps.contains_key(&instance) {
                return Err(Error::Conflict);
            }
            let commands = install_commands(&self.0.registry, &instance, &descriptor, handlers)?;
            state.next_generation = state
                .next_generation
                .checked_add(1)
                .ok_or(Error::Unavailable)?;
            let generation = state.next_generation;
            state.apps.insert(instance.clone(), AppRecord {
                app: descriptor.app.clone(),
                title: descriptor.title,
                identity,
                generation,
                commands,
            });
            generation
        };
        ChangeListeners::notify(&self.0.listeners);
        Ok(AppLease {
            shared: self.0.clone(),
            app: descriptor.app,
            instance,
            generation,
        })
    }

    /// Return all matching registered receivers sorted deterministically by
    /// `(title_key, app_title, app, command_id, instance)`.
    pub fn eligible(
        &self,
        kind: &Kind,
        representation: &str,
        command: Option<&CommandId>,
    ) -> Result<Vec<AppCandidate>, Error> {
        if !valid_media_type(representation) {
            return Err(Error::Invalid);
        }
        let state = lock(&self.0.state);
        let mut candidates = Vec::new();
        for (instance, record) in &state.apps {
            for registered in record.commands.values() {
                if command.is_some_and(|id| id != &registered.spec.id) {
                    continue;
                }
                let InputSpec::One {
                    kind: spec_kind,
                    representation: spec_rep,
                } = &registered.spec.input
                else {
                    continue;
                };
                if spec_kind != kind || spec_rep != representation {
                    continue;
                }
                candidates.push(AppCandidate {
                    app: record.app.clone(),
                    app_title: record.title.clone(),
                    instance: instance.clone(),
                    offer: Offer {
                        target: registered.registration.target(),
                        spec: registered.spec.clone(),
                        enabled: registered.enabled,
                    },
                });
            }
        }
        sort_candidates(&mut candidates);
        Ok(candidates)
    }

    /// Save an explicit user preference for a `(kind, representation, command)` route.
    pub fn set_preference(
        &self,
        kind: Kind,
        representation: impl Into<String>,
        command: CommandId,
        app: AppId,
    ) -> Result<(), Error> {
        let representation = representation.into();
        if !valid_media_type(&representation) {
            return Err(Error::Invalid);
        }
        lock(&self.0.state)
            .preferences
            .insert((kind, representation, command), app);
        ChangeListeners::notify(&self.0.listeners);
        Ok(())
    }

    pub fn clear_preference(&self, kind: &Kind, representation: &str, command: &CommandId) -> bool {
        let removed = lock(&self.0.state)
            .preferences
            .remove(&(kind.clone(), representation.to_owned(), command.clone()))
            .is_some();
        if removed {
            ChangeListeners::notify(&self.0.listeners);
        }
        removed
    }

    pub fn preference(
        &self,
        kind: &Kind,
        representation: &str,
        command: &CommandId,
    ) -> Option<AppId> {
        lock(&self.0.state)
            .preferences
            .get(&(kind.clone(), representation.to_owned(), command.clone()))
            .cloned()
    }

    /// Determine whether one enabled receiver can run directly, a saved
    /// preference applies, or an explicit user choice is required.
    pub fn choose(
        &self,
        kind: &Kind,
        representation: &str,
        command: &CommandId,
    ) -> Result<Choice, Error> {
        self.choose_any(kind, &[representation.to_owned()], command)
    }

    /// Search all advertised representations for eligible enabled receivers
    /// without duplicating any receiver.
    pub fn choose_any(
        &self,
        kind: &Kind,
        representations: &[String],
        command: &CommandId,
    ) -> Result<Choice, Error> {
        if representations.is_empty() || representations.iter().any(|rep| !valid_media_type(rep)) {
            return Err(Error::Invalid);
        }
        let state = lock(&self.0.state);
        let mut seen_targets = BTreeSet::new();
        let mut enabled = Vec::new();
        for (instance, record) in &state.apps {
            let Some(registered) = record.commands.get(command) else {
                continue;
            };
            if !registered.enabled {
                continue;
            }
            let InputSpec::One {
                kind: spec_kind,
                representation: spec_rep,
            } = &registered.spec.input
            else {
                continue;
            };
            if spec_kind != kind || !representations.iter().any(|rep| rep == spec_rep) {
                continue;
            }
            let target = registered.registration.target();
            if !seen_targets.insert(target.clone()) {
                continue;
            }
            enabled.push(AppCandidate {
                app: record.app.clone(),
                app_title: record.title.clone(),
                instance: instance.clone(),
                offer: Offer {
                    target,
                    spec: registered.spec.clone(),
                    enabled: true,
                },
            });
        }
        sort_candidates(&mut enabled);
        let preference = representations.iter().find_map(|rep| {
            state
                .preferences
                .get(&(kind.clone(), rep.clone(), command.clone()))
                .cloned()
        });
        drop(state);

        match enabled.len() {
            0 => Ok(Choice::None),
            1 => Ok(Choice::Single(enabled.remove(0))),
            _ => {
                if let Some(preferred) = preference {
                    let matches: Vec<usize> = enabled
                        .iter()
                        .enumerate()
                        .filter_map(|(i, c)| (c.app == preferred).then_some(i))
                        .collect();
                    if let [index] = matches.as_slice() {
                        let chosen = enabled.remove(*index);
                        return Ok(Choice::Preferred {
                            chosen,
                            alternatives: enabled,
                        });
                    }
                }
                Ok(Choice::Ambiguous(enabled))
            },
        }
    }

    /// Resolve a durable shortcut against live registered instances.
    pub fn resolve_shortcut(&self, shortcut: &Shortcut) -> Result<AppCandidate, Error> {
        let state = lock(&self.0.state);
        let mut matches = Vec::new();
        for (instance, record) in &state.apps {
            if record.app != shortcut.app {
                continue;
            }
            let Some(registered) = record.commands.get(&shortcut.command) else {
                continue;
            };
            let target = registered.registration.target();
            if target.document != shortcut.document {
                continue;
            }
            matches.push(AppCandidate {
                app: record.app.clone(),
                app_title: record.title.clone(),
                instance: instance.clone(),
                offer: Offer {
                    target,
                    spec: registered.spec.clone(),
                    enabled: registered.enabled,
                },
            });
        }
        drop(state);
        match matches.len() {
            0 => Err(Error::Unavailable),
            1 => {
                let candidate = matches.remove(0);
                if !candidate.offer.enabled {
                    return Err(Error::Disabled);
                }
                Ok(candidate)
            },
            _ => Err(Error::Conflict),
        }
    }

    /// Mint a fresh, single-recipient grant strictly for the chosen live target.
    /// The directory lock is released before calling into the object source.
    pub fn offer_to(
        &self,
        client: &Client,
        target: &CommandRef,
        object: ObjectRef,
        source: Arc<dyn ObjectSource>,
    ) -> Result<Grant, Error> {
        let registration = self.live_registration(target)?;
        self.0.registry.offer(client, &registration, object, source)
    }

    /// Mint a fresh, single-recipient grant for a chosen `InputSpec::None` target.
    pub fn offer_empty_to(&self, client: &Client, target: &CommandRef) -> Result<Grant, Error> {
        let registration = self.live_registration(target)?;
        self.0.registry.offer_empty(client, &registration)
    }

    /// Recheck the exact row without rebuilding all eligible receivers.
    pub(crate) fn matches_candidate(&self, candidate: &AppCandidate) -> bool {
        let state = lock(&self.0.state);
        let Some(record) = state.apps.get(&candidate.instance) else {
            return false;
        };
        let offer = &candidate.offer;
        record.app == candidate.app
            && record.title == candidate.app_title
            && offer.enabled
            && record.commands.get(&offer.spec.id).is_some_and(|command| {
                command.enabled
                    && command.spec == offer.spec
                    && command.registration.target() == offer.target
            })
    }

    fn live_registration(&self, target: &CommandRef) -> Result<Arc<Registration>, Error> {
        let state = lock(&self.0.state);
        let registered = state
            .apps
            .get(&target.instance)
            .and_then(|record| record.commands.get(&target.command))
            .ok_or(Error::Stale)?;
        if registered.registration.target() != *target {
            return Err(Error::Stale);
        }
        Ok(registered.registration.clone())
    }
}

/// Active registration lease for one app instance. Dropping it unregisters
/// every command for that instance and invalidates its targets.
pub struct AppLease {
    shared: Arc<DirectoryShared>,
    app: AppId,
    instance: InstanceId,
    generation: u64,
}

impl AppLease {
    pub fn app(&self) -> &AppId {
        &self.app
    }

    pub fn instance(&self) -> &InstanceId {
        &self.instance
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn targets(&self) -> BTreeMap<CommandId, CommandRef> {
        let state = lock(&self.shared.state);
        state
            .apps
            .get(&self.instance)
            .filter(|record| record.generation == self.generation)
            .map(|record| {
                record
                    .commands
                    .iter()
                    .map(|(id, cmd)| (id.clone(), cmd.registration.target()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_enabled(&self, command: &CommandId, enabled: bool) -> Result<(), Error> {
        {
            let mut state = lock(&self.shared.state);
            let registered = state
                .apps
                .get_mut(&self.instance)
                .filter(|record| record.generation == self.generation)
                .and_then(|record| record.commands.get_mut(command))
                .ok_or(Error::Stale)?;
            registered.enabled = enabled;
            registered.registration.set_enabled(enabled);
        }
        ChangeListeners::notify(&self.shared.listeners);
        Ok(())
    }

    /// Validate a reloaded descriptor and handler set first, then replace all
    /// registrations atomically under the registry lock. Any validation,
    /// policy or installation error preserves the previous app intact, even
    /// while an overlapping `offer_to` is describing an object.
    pub fn reload(
        &mut self,
        descriptor: AppDescriptor,
        mut handlers: BTreeMap<CommandId, Arc<dyn CommandHandler>>,
    ) -> Result<(), Error> {
        if descriptor.app != self.app {
            return Err(Error::Invalid);
        }
        let previous = {
            let mut state = lock(&self.shared.state);
            let (identity, old_targets) = {
                let record = state
                    .apps
                    .get(&self.instance)
                    .filter(|record| record.generation == self.generation)
                    .ok_or(Error::Stale)?;
                let targets: Vec<CommandRef> = record
                    .commands
                    .values()
                    .map(|cmd| cmd.registration.target())
                    .collect();
                (record.identity.clone(), targets)
            };
            validate_registration(&self.shared.policy, &identity, &descriptor, &handlers)?;
            let next_generation = state
                .next_generation
                .checked_add(1)
                .ok_or(Error::Unavailable)?;

            let mut specs_and_handlers = Vec::with_capacity(descriptor.commands.len());
            for spec in &descriptor.commands {
                let handler = handlers.remove(&spec.id).ok_or(Error::Invalid)?;
                specs_and_handlers.push((spec.clone(), handler));
            }
            // Replace registrations atomically inside Registry while the old
            // AppRecord is still present in `state.apps`, so any failure leaves
            // the working player untouched and able to retry.
            let registrations = self.shared.registry.replace_app(
                &self.instance,
                &old_targets,
                specs_and_handlers,
            )?;
            let mut commands = BTreeMap::new();
            for (spec, registration) in descriptor.commands.into_iter().zip(registrations) {
                commands.insert(spec.id.clone(), RegisteredCommand {
                    registration: Arc::new(registration),
                    spec,
                    enabled: true,
                });
            }
            state.next_generation = next_generation;
            let previous = state.apps.insert(self.instance.clone(), AppRecord {
                app: descriptor.app,
                title: descriptor.title,
                identity,
                generation: next_generation,
                commands,
            });
            self.generation = next_generation;
            previous
        };
        drop(previous);
        ChangeListeners::notify(&self.shared.listeners);
        Ok(())
    }
}

impl Drop for AppLease {
    fn drop(&mut self) {
        let removed = {
            let mut state = lock(&self.shared.state);
            if state
                .apps
                .get(&self.instance)
                .is_some_and(|record| record.generation == self.generation)
            {
                state.apps.remove(&self.instance)
            } else {
                None
            }
        };
        if let Some(record) = removed {
            // An offer may retain a registration through a slow describe.
            // Retire the target before returning even in that case.
            for command in record.commands.into_values() {
                if Arc::strong_count(&command.registration) > 1 {
                    command.registration.unregister();
                }
            }
            ChangeListeners::notify(&self.shared.listeners);
        }
    }
}

fn validate_registration(
    policy: &AppPolicy,
    identity: &AppIdentity,
    descriptor: &AppDescriptor,
    handlers: &BTreeMap<CommandId, Arc<dyn CommandHandler>>,
) -> Result<(), Error> {
    policy.check(identity, descriptor)?;
    if handlers.len() != descriptor.commands.len() {
        return Err(Error::Invalid);
    }
    for spec in &descriptor.commands {
        if !handlers.contains_key(&spec.id) {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}

fn install_commands(
    registry: &Registry,
    instance: &InstanceId,
    descriptor: &AppDescriptor,
    mut handlers: BTreeMap<CommandId, Arc<dyn CommandHandler>>,
) -> Result<BTreeMap<CommandId, RegisteredCommand>, Error> {
    let mut installed = BTreeMap::new();
    for spec in &descriptor.commands {
        let handler = handlers.remove(&spec.id).ok_or(Error::Invalid)?;
        let registration = registry.register(instance.as_str(), spec.clone(), handler)?;
        installed.insert(spec.id.clone(), RegisteredCommand {
            registration: Arc::new(registration),
            spec: spec.clone(),
            enabled: true,
        });
    }
    Ok(installed)
}

fn sort_candidates(candidates: &mut [AppCandidate]) {
    candidates.sort_by(|a, b| {
        (
            &a.offer.spec.title_key,
            &a.app_title,
            &a.app,
            &a.offer.spec.id,
            &a.instance,
        )
            .cmp(&(
                &b.offer.spec.title_key,
                &b.app_title,
                &b.app,
                &b.offer.spec.id,
                &b.instance,
            ))
    });
}
